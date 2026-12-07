"""Android 端桥接模块：由 Kotlin 通过 Chaquopy 调用。

只暴露一个简单入口 run_quick()，内部复用 pixiv_novel_toolkit 的下载与成书流程。
运行日志写入 Kotlin 指定的文件，App 轮询该文件显示进度。
"""

import json
import logging
import os
import re
import sys
import traceback
from urllib.parse import urlparse

from requests import exceptions as requests_exceptions

from pixiv_novel_toolkit.chapters.splitting import sanitize_filename_part
from pixiv_novel_toolkit.downloads import scraper as scraper_module
from pixiv_novel_toolkit.downloads.endpoints import novel_detail_url
from pixiv_novel_toolkit.downloads.parsing import clean_html, parse_pixiv_novel_id
from pixiv_novel_toolkit.downloads.scraper import PixivNovelScraper
from pixiv_novel_toolkit.epub.builder import EpubBuilder
from pixiv_novel_toolkit.postprocess.book_info import format_update_date, format_word_count
from pixiv_novel_toolkit.postprocess.formatting import BatchTxtFileFormatter
from pixiv_novel_toolkit.postprocess.merging import TxtFileMerger
from pixiv_novel_toolkit.quick import build_series_book

LOGGER = logging.getLogger("app_bridge")
_LOGGING_HANDLERS = []


class _LogTqdm:
    """tqdm 的轻量替代：迭代时把进度写进日志，供 App 轮询显示。"""

    def __init__(self, iterable=None, total=None, desc="", unit="", **kwargs):
        self.iterable = iterable
        if total is None and hasattr(iterable, "__len__"):
            total = len(iterable)
        self.total = total
        self.desc = desc or ""
        self.unit = unit or ""
        self.n = 0
        self._step = max(1, (self.total or 1) // 20)

    def __iter__(self):
        if self.iterable is None:
            return iter(())
        return self._iterate()

    def _iterate(self):
        for item in self.iterable:
            yield item
            self.update(1)

    def update(self, n=1):
        self.n += n
        if self.total and (self.n % self._step == 0 or self.n >= self.total):
            LOGGER.info(
                "%s：%d/%d %s",
                self.desc,
                min(self.n, self.total),
                self.total,
                self.unit,
            )

    def close(self):
        pass

    def set_description(self, *args, **kwargs):
        pass

    def set_postfix(self, *args, **kwargs):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *exc_info):
        self.close()
        return False


def _configure_logging(log_path):
    """把根日志同时写入本次运行的独立日志文件。"""
    root = logging.getLogger()
    root.setLevel(logging.INFO)

    for handler in _LOGGING_HANDLERS:
        root.removeHandler(handler)
        handler.close()
    _LOGGING_HANDLERS.clear()

    directory = os.path.dirname(log_path)
    if directory:
        os.makedirs(directory, exist_ok=True)

    file_handler = logging.FileHandler(log_path, mode="w", encoding="utf-8")
    file_handler.setFormatter(logging.Formatter("%(asctime)s  %(message)s", "%H:%M:%S"))
    root.addHandler(file_handler)
    _LOGGING_HANDLERS.append(file_handler)

    has_stream = any(
        isinstance(handler, logging.StreamHandler)
        and not isinstance(handler, logging.FileHandler)
        for handler in root.handlers
    )
    if not has_stream:
        stream_handler = logging.StreamHandler(sys.stderr)
        stream_handler.setFormatter(logging.Formatter("%(message)s"))
        root.addHandler(stream_handler)


def _sanitize_output_stem(title, fallback):
    stem = sanitize_filename_part(title or "").strip()
    stem = re.sub(r"\s+", " ", stem).rstrip(" .")[:120].rstrip(" .")
    return stem or fallback


def _write_single_book_info(path, title, author, date_value, word_count, description):
    """按 000 书籍信息.txt 的既有格式写入单篇元数据。"""
    lines = [
        "书籍信息",
        "",
        title or "未填",
        "",
        "作者：%s" % (author or "未填"),
        "",
        "连载平台：Pixiv",
        "",
        "连载状态：单篇（%s）" % format_update_date(date_value),
        "",
        "字数：%s" % format_word_count(word_count),
        "",
        "简介：",
        "",
        (description or "").strip() or "（暂无简介）",
        "",
    ]
    with open(path, "w", encoding="utf-8") as file_obj:
        file_obj.write("\n".join(lines))


def _normalize_single_chapter(standardized_dir):
    """去掉 formatter 为单篇注入的“第一章”前缀，文件名与首行统一为作品名。"""
    marker = re.compile(r"^第[一二三四五六七八九十百千零〇0-9]+章[\s　]+(.+)$")
    for name in os.listdir(standardized_dir):
        number_match = re.match(r"^(\d{1,4})[\s　]", name)
        if not number_match or not name.lower().endswith(".txt"):
            continue
        if name.startswith("000 "):
            continue
        path = os.path.join(standardized_dir, name)
        try:
            with open(path, "r", encoding="utf-8") as file_obj:
                content = file_obj.read()
        except OSError:
            continue
        lines = content.split("\n")
        if not lines:
            continue
        title_match = marker.match(lines[0].strip())
        if not title_match:
            continue
        chapter_title = title_match.group(1).strip()
        lines[0] = chapter_title
        with open(path, "w", encoding="utf-8") as file_obj:
            file_obj.write("\n".join(lines))

        new_name = "%s %s.txt" % (number_match.group(1), chapter_title)
        if new_name != name:
            new_path = os.path.join(standardized_dir, new_name)
            if os.path.exists(new_path):
                os.remove(new_path)
            os.replace(path, new_path)


def run_quick(url, base_dir, cookie="", workers=2, log_path=""):
    """下载系列并生成 EPUB，返回 JSON 字符串。"""
    try:
        os.makedirs(base_dir, exist_ok=True)
        if not log_path:
            log_path = os.path.join(base_dir, "app.log")
        _configure_logging(log_path)

        # 让下载器使用写入日志的进度条，而不是控制台 tqdm。
        scraper_module.tqdm = _LogTqdm

        LOGGER.info("开始处理系列：%s", url)
        LOGGER.info("输出目录：%s", base_dir)

        scraper = PixivNovelScraper(cookie=cookie, base_dir=base_dir)
        result = build_series_book(
            scraper,
            url,
            workers=int(workers) if workers else 1,
        )

        if result is None:
            return json.dumps(
                {"ok": False, "error": "下载或成书失败，请查看运行日志"},
                ensure_ascii=False,
            )

        LOGGER.info("成书完成：%s", result.epub_file)
        return json.dumps(
            {
                "ok": True,
                "epub": result.epub_file,
                "txt": result.txt_file,
                "title": os.path.splitext(os.path.basename(result.epub_file))[0],
                "work_dir": result.work_dir,
            },
            ensure_ascii=False,
        )
    except Exception as exc:
        LOGGER.error("运行失败：%s\n%s", exc, traceback.format_exc())
        return json.dumps(
            {"ok": False, "error": "%s: %s" % (type(exc).__name__, exc)},
            ensure_ascii=False,
        )


def run_single(novel_target, base_dir, cookie="", log_path=""):
    """下载 Pixiv 单篇小说并生成 EPUB，返回 JSON 字符串。"""
    try:
        os.makedirs(base_dir, exist_ok=True)
        if not log_path:
            log_path = os.path.join(base_dir, "app.log")
        _configure_logging(log_path)
        scraper_module.tqdm = _LogTqdm

        novel_id = parse_pixiv_novel_id(novel_target)
        LOGGER.info("开始处理单篇：%s", novel_id)

        scraper = PixivNovelScraper(cookie=cookie, base_dir=base_dir)
        LOGGER.info("[1/3] 下载单篇正文与插图")
        if not scraper.download_novel(novel_id, 1):
            return json.dumps(
                {"ok": False, "error": "单篇下载失败，请查看运行日志"},
                ensure_ascii=False,
            )

        work_dir = scraper.build_novel_output_dir(novel_id)
        chapters_dir = scraper.build_chapters_dir(work_dir)
        standardized_dir = os.path.join(work_dir, "standardized")
        os.makedirs(standardized_dir, exist_ok=True)

        if not os.path.isdir(chapters_dir) or not any(
            name.lower().endswith(".txt") for name in os.listdir(chapters_dir)
        ):
            return json.dumps(
                {"ok": False, "error": "下载完成但未找到正文 TXT"},
                ensure_ascii=False,
            )

        # 详情接口用于书名、作者、简介、封面和字数。
        detail = scraper.request_json(
            novel_detail_url(novel_id),
            timeout=25,
            purpose="novel metadata request",
        )
        body = detail.get("body") or {}
        title = str(body.get("title") or "").strip() or ("novel_%s" % novel_id)
        author = str(body.get("userName") or "").strip()
        description = clean_html(body.get("description") or "")
        word_count = (
            body.get("characterCount")
            or body.get("wordCount")
            or len(body.get("content") or "")
        )
        date_value = body.get("uploadDate") or body.get("createDate") or ""

        cover_path = ""
        cover_url = body.get("coverUrl")
        if cover_url:
            ext = os.path.splitext(urlparse(cover_url).path)[1].lower() or ".jpg"
            if ext not in (".jpg", ".jpeg", ".png", ".gif", ".webp"):
                ext = ".jpg"
            candidate = os.path.join(work_dir, "cover%s" % ext)
            if scraper.download_image(cover_url, candidate):
                cover_path = candidate
            else:
                LOGGER.warning("封面下载失败：%s", cover_url)

        LOGGER.info("[2/3] 标准化单篇正文")
        BatchTxtFileFormatter(chapters_dir, standardized_dir).format_all_files()
        _normalize_single_chapter(standardized_dir)

        info_path = os.path.join(standardized_dir, "000 书籍信息.txt")
        _write_single_book_info(
            info_path,
            title,
            author,
            date_value,
            word_count,
            description,
        )

        stem = _sanitize_output_stem(title, "novel_%s" % novel_id)
        txt_file = os.path.join(work_dir, "%s.txt" % stem)
        epub_file = os.path.join(work_dir, "%s.epub" % stem)

        LOGGER.info("[3/3] 合并 TXT 并打包 EPUB")
        merged = TxtFileMerger(
            [standardized_dir],
            txt_file,
            update_info=False,
        ).merge_txt_files()
        if not merged:
            return json.dumps(
                {"ok": False, "error": "TXT 合并失败"},
                ensure_ascii=False,
            )

        built = EpubBuilder(
            [standardized_dir],
            epub_file,
            title=title,
            author=author,
            cover=cover_path or None,
        ).build()
        if not built:
            return json.dumps(
                {"ok": False, "error": "EPUB 打包失败"},
                ensure_ascii=False,
            )

        LOGGER.info("单篇成书完成：%s", epub_file)
        return json.dumps(
            {
                "ok": True,
                "epub": epub_file,
                "txt": txt_file,
                "title": stem,
                "work_dir": work_dir,
            },
            ensure_ascii=False,
        )
    except Exception as exc:
        LOGGER.error("单篇运行失败：%s\n%s", exc, traceback.format_exc())
        return json.dumps(
            {"ok": False, "error": "%s: %s" % (type(exc).__name__, exc)},
            ensure_ascii=False,
        )


def _download_avatar(scraper, user_id, base_dir, image_url):
    """下载 Pixiv 头像到本地，失败时返回空字符串。"""
    if not image_url:
        return ""
    ext = os.path.splitext(urlparse(image_url).path)[1].lower() or ".png"
    if ext not in (".jpg", ".jpeg", ".png", ".gif", ".webp"):
        ext = ".png"
    avatar_dir = os.path.join(base_dir, "avatars")
    os.makedirs(avatar_dir, exist_ok=True)
    path = os.path.join(avatar_dir, "%s%s" % (user_id or "user", ext))
    if scraper.download_image(image_url, path):
        return path
    return ""


def check_cookie(cookie, base_dir, log_path=""):
    """验证 Pixiv Cookie 是否处于登录状态，返回用户名、用户 ID 与头像路径。"""
    try:
        os.makedirs(base_dir, exist_ok=True)
        if not log_path:
            log_path = os.path.join(base_dir, "cookie_check.log")
        _configure_logging(log_path)
        scraper = PixivNovelScraper(cookie=cookie, base_dir=base_dir)
        data = scraper.request_json(
            "https://www.pixiv.net/ajax/user/self?lang=zh",
            timeout=20,
            purpose="login check",
        )
        user = data.get("userData")
        if isinstance(user, dict):
            user_id = str(user.get("id") or user.get("userId") or "").strip()
            name = str(user.get("name") or user.get("pixivId") or user_id or "").strip()

            avatar_url = ""
            for key in ("profileImg", "profileImgBig", "profileImageUrl", "image", "imageBig"):
                value = user.get(key)
                if isinstance(value, str) and value.startswith("http"):
                    avatar_url = value
                    break
            if not avatar_url and user_id:
                try:
                    profile = scraper.request_json(
                        "https://www.pixiv.net/ajax/user/%s?full=1" % user_id,
                        timeout=20,
                        purpose="profile request",
                    )
                    profile_body = profile.get("body") or {}
                    avatar_url = str(
                        profile_body.get("image") or profile_body.get("imageBig") or ""
                    )
                except Exception as exc:
                    LOGGER.warning("获取头像信息失败：%s", exc)
            avatar_path = _download_avatar(scraper, user_id, base_dir, avatar_url)

            LOGGER.info("Cookie 检测通过：%s (userId=%s)", name or "(已登录)", user_id)
            return json.dumps(
                {
                    "ok": True,
                    "name": name,
                    "userId": user_id,
                    "avatar": avatar_path,
                    "message": "Cookie 有效",
                },
                ensure_ascii=False,
            )
        LOGGER.info("Cookie 检测失败：未登录")
        return json.dumps(
            {"ok": False, "error": "未登录：Cookie 无效或已过期"},
            ensure_ascii=False,
        )
    except requests_exceptions.HTTPError as exc:
        status = getattr(exc.response, "status_code", None)
        if status in (401, 403):
            LOGGER.info("Cookie 检测失败：HTTP %s", status)
            return json.dumps(
                {"ok": False, "error": "未登录或 Cookie 已过期（%s）" % status},
                ensure_ascii=False,
            )
        LOGGER.error("Cookie 检测请求失败：%s", exc)
        return json.dumps(
            {"ok": False, "error": "请求失败：%s" % exc},
            ensure_ascii=False,
        )
    except Exception as exc:
        LOGGER.error("Cookie 检测异常：%s", exc)
        return json.dumps(
            {"ok": False, "error": "%s: %s" % (type(exc).__name__, exc)},
            ensure_ascii=False,
        )
