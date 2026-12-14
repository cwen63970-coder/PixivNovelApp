"""Android 端桥接模块：由 Kotlin 通过 Chaquopy 调用。

暴露三个入口：run_quick()（系列，可选章节）、run_single()（单篇）、
check_cookie()（账号检测），另有 fetch_series_chapters() 供界面拉取
系列章节列表做勾选。内部复用 pixiv_novel_toolkit 的下载与成书流程。
运行日志写入 Kotlin 指定的文件，App 轮询该文件显示进度。

本文件是 App 自己的桥接层，不在 sync-python.ps1 的同步范围内；
选章逻辑都放在这里，避免改动上游复制过来的 pixiv_novel_toolkit。
"""

import glob
import json
import logging
import os
import re
import shutil
import sys
import traceback
from concurrent.futures import ThreadPoolExecutor, as_completed
from urllib.parse import urlparse

from requests import exceptions as requests_exceptions

from pixiv_novel_toolkit.chapters.markers import chapter_number_to_chinese
from pixiv_novel_toolkit.chapters.splitting import (
    build_chapter_filename,
    sanitize_filename_part,
    truncate_text_to_bytes,
)
from pixiv_novel_toolkit.downloads import load_record_rows
from pixiv_novel_toolkit.downloads import scraper as scraper_module
from pixiv_novel_toolkit.downloads.endpoints import novel_detail_url, series_content_url
from pixiv_novel_toolkit.downloads.parsing import (
    clean_filename,
    clean_html,
    parse_pixiv_novel_id,
    parse_pixiv_series_id,
)
from pixiv_novel_toolkit.downloads.scraper import PixivNovelScraper
from pixiv_novel_toolkit.downloads.series import (
    extract_series_contents,
    initial_series_metadata,
    next_series_cursor,
    parse_series_overview,
)
from pixiv_novel_toolkit.epub.builder import EpubBuilder
from pixiv_novel_toolkit.postprocess.book_info import (
    format_update_date,
    format_word_count,
    parse_book_info_file,
)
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


def _failure_payload(exc):
    """把常见网络/Cookie 错误转换成界面能直接展示的中文提示。"""
    status = getattr(getattr(exc, "response", None), "status_code", None)
    if status in (401, 403):
        return {
            "ok": False,
            "authError": True,
            "error": (
                "Cookie 未登录、已过期或没有权限（HTTP %s）。"
                "请点账号栏「重新检测」，或重新粘贴 Cookie 后再试。"
                % status
            ),
        }
    if status == 429:
        return {
            "ok": False,
            "authError": False,
            "error": "Pixiv 返回 429 限流，请等待几分钟后再试。",
        }
    if isinstance(exc, requests_exceptions.Timeout):
        return {
            "ok": False,
            "authError": False,
            "error": "请求超时，请检查网络或 VPN 后重试。",
        }
    return {
        "ok": False,
        "authError": False,
        "error": "%s: %s" % (type(exc).__name__, exc),
    }


def _sanitize_output_stem(title, fallback):
    stem = sanitize_filename_part(title or "").strip()
    # 按字节截断：中文标题按字符截断仍可能超过文件名 255 字节上限。
    stem = truncate_text_to_bytes(
        re.sub(r"\s+", " ", stem).rstrip(" ."), 200
    ).rstrip(" .")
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

        new_name = build_chapter_filename(
            number_match.group(1), clean_filename(chapter_title)
        )
        if new_name != name:
            new_path = os.path.join(standardized_dir, new_name)
            if os.path.exists(new_path):
                os.remove(new_path)
            os.replace(path, new_path)


def _series_content_metadata(data):
    """从 series_content 响应里提取按小说 ID 索引的元数据。

    有些系列/账号的响应里 seriesContents 只带 ID 与顺序，标题、字数等
    放在同响应的 thumbnails.novel 里，需要按 ID 合并。
    """
    body = data.get("body") or {}
    sources = []
    for container in (body, body.get("page") or {}):
        if not isinstance(container, dict):
            continue
        thumbnails = container.get("thumbnails") or {}
        if isinstance(thumbnails, dict):
            sources.append(thumbnails.get("novel"))
        sources.append(container.get("novels"))
    metadata = {}
    for source in sources:
        if isinstance(source, dict):
            entries = source.values()
        elif isinstance(source, list):
            entries = source
        else:
            continue
        for entry in entries:
            if isinstance(entry, dict) and entry.get("id"):
                metadata.setdefault(str(entry["id"]), entry)
    return metadata


def fetch_series_chapters(url, base_dir, cookie="", log_path=""):
    """拉取系列章节列表供界面勾选，返回 JSON 字符串。

    每章包含位置（1 起）、小说 ID、标题、字数、更新时间与是否已下载。
    只请求目录接口，不下载正文。
    """
    try:
        os.makedirs(base_dir, exist_ok=True)
        if not log_path:
            log_path = os.path.join(base_dir, "chapter-list.log")
        _configure_logging(log_path)

        series_id = parse_pixiv_series_id(url)
        scraper = PixivNovelScraper(cookie=cookie, base_dir=base_dir)
        work_dir = scraper.build_series_output_dir(series_id)
        chapters_dir = scraper.build_chapters_dir(work_dir)

        series_info = initial_series_metadata(series_id)
        try:
            overview = scraper.fetch_series_overview(series_id)
            series_info = parse_series_overview(overview, series_id)
        except Exception as exc:
            LOGGER.warning("获取系列总览失败，将用章节列表补齐信息：%s", exc)

        chapters = []
        last_order = 0
        page_limit = 30
        for _ in range(1000):
            data = scraper.request_json(
                series_content_url(series_id, page_limit, last_order),
                timeout=25,
                purpose="series chapter list request",
            )
            if data.get("error"):
                raise RuntimeError(data.get("message") or "获取章节列表失败")
            contents = extract_series_contents(data)
            if not contents:
                break
            metadata = _series_content_metadata(data)
            for item in contents:
                position = len(chapters) + 1
                novel_id = str(item.get("id") or "")
                meta = metadata.get(novel_id) or {}
                nested = item.get("novel") if isinstance(item.get("novel"), dict) else {}

                def pick(*keys):
                    for source in (item, meta, nested):
                        for key in keys:
                            if source.get(key):
                                return source[key]
                    return None

                chapters.append(
                    {
                        "position": position,
                        "id": novel_id,
                        "title": str(pick("title") or "").strip(),
                        "wordCount": pick(
                            "characterCount", "textCount", "wordCount"
                        )
                        or 0,
                        "uploadDate": pick(
                            "uploadDate", "createDate", "updateDate"
                        )
                        or "",
                        "downloaded": scraper.chapter_file_exists(
                            chapters_dir, position
                        ),
                    }
                )
                if series_info["title"] == "series_%s" % series_id:
                    series_info["title"] = (
                        pick("seriesTitle") or series_info["title"]
                    )
                if not series_info["author"]:
                    series_info["author"] = (
                        pick("userName", "authorName") or ""
                    )
            if len(contents) < page_limit:
                break
            next_cursor = next_series_cursor(contents, last_order, page_limit)
            if next_cursor == last_order:
                break
            last_order = next_cursor

        # 仍有章节缺标题时，用系列标题列表接口补齐（只多发一次请求，
        # 避免逐章拉详情加重限流）。
        if chapters and any(not chapter["title"] for chapter in chapters):
            try:
                data = scraper.request_json(
                    "https://www.pixiv.net/ajax/novel/series/%s/content_titles?lang=zh"
                    % series_id,
                    timeout=25,
                    purpose="series content titles request",
                )
                body = data.get("body") or []
                if isinstance(body, dict):
                    entries = (
                        body.get("contentTitles")
                        or body.get("seriesContents")
                        or body.get("novels")
                        or []
                    )
                else:
                    entries = body
                titles = {
                    str(entry["id"]): str(entry.get("title") or "").strip()
                    for entry in entries
                    if isinstance(entry, dict) and entry.get("id")
                }
                filled = 0
                for chapter in chapters:
                    if not chapter["title"] and titles.get(chapter["id"]):
                        chapter["title"] = titles[chapter["id"]]
                        filled += 1
                if filled:
                    LOGGER.info("已用标题列表接口补齐 %d 章标题", filled)
            except Exception as exc:
                LOGGER.warning("补齐章节标题失败：%s", exc)

        if not chapters:
            return json.dumps(
                {
                    "ok": False,
                    "error": "没有找到章节，请确认系列链接与 Cookie 是否有效",
                },
                ensure_ascii=False,
            )

        LOGGER.info(
            "章节列表获取完成：系列 %s，共 %d 章", series_id, len(chapters)
        )
        return json.dumps(
            {
                "ok": True,
                "seriesId": series_id,
                "title": series_info["title"],
                "author": series_info["author"],
                "total": len(chapters),
                "chapters": chapters,
            },
            ensure_ascii=False,
        )
    except Exception as exc:
        LOGGER.error("获取章节列表失败：%s\n%s", exc, traceback.format_exc())
        return json.dumps(_failure_payload(exc), ensure_ascii=False)


def _parse_selection(selection_json):
    """解析界面传来的选章 JSON；为空返回 None（表示下载全部）。"""
    if not selection_json or not str(selection_json).strip():
        return None
    payload = json.loads(selection_json)
    if isinstance(payload, list):
        payload = {"chapters": payload}
    raw_chapters = payload.get("chapters") or []
    chapters = []
    seen_positions = set()
    for entry in raw_chapters:
        if isinstance(entry, dict):
            position = int(entry.get("position") or 0)
            novel_id = str(entry.get("id") or "").strip()
            title = str(entry.get("title") or "").strip()
        else:
            position = int(entry)
            novel_id = ""
            title = ""
        if position < 1 or position in seen_positions:
            continue
        seen_positions.add(position)
        chapters.append(
            {"position": position, "id": novel_id, "title": title}
        )
    chapters.sort(key=lambda item: item["position"])
    if not chapters:
        return None
    return {
        "collectionKey": str(payload.get("collectionKey") or "").strip(),
        "total": int(payload.get("total") or 0),
        "title": str(payload.get("title") or "").strip(),
        "author": str(payload.get("author") or "").strip(),
        "chapters": chapters,
    }


def _selection_label(positions):
    """生成输出文件名中的选章后缀。

    连续选择用“第11-21章”；非连续选择列出实际章号，避免两次不同的
    “已选5章”互相覆盖；章号太多时改用短哈希，保证文件名长度可控。
    """
    if positions == list(range(positions[0], positions[-1] + 1)):
        if len(positions) == 1:
            return "（第%d章）" % positions[0]
        return "（第%d-%d章）" % (positions[0], positions[-1])
    joined = "、".join(str(position) for position in positions)
    if len(joined) <= 30:
        return "（已选%s章）" % joined
    import hashlib

    digest = hashlib.sha1(joined.encode("utf-8")).hexdigest()[:6]
    return "（已选%d章-%s）" % (len(positions), digest)


def _restore_original_chapter_numbers(standardized_dir, positions):
    """把格式化时顺序重排的章号恢复为系列中的原始章号。"""
    marker = re.compile(r"^第[一二三四五六七八九十百千万零〇0-9]+章[\s　]+(.+)$")
    selected = set(positions)
    for name in sorted(os.listdir(standardized_dir)):
        number_match = re.match(r"^(\d{1,4})[\s　]", name)
        if not number_match or not name.lower().endswith(".txt"):
            continue
        position = int(number_match.group(1))
        if position not in selected or "番外" in name:
            continue
        path = os.path.join(standardized_dir, name)
        with open(path, "r", encoding="utf-8") as file_obj:
            content = file_obj.read()
        lines = content.split("\n")
        if not lines:
            continue
        title_match = marker.match(lines[0].strip())
        if not title_match:
            continue
        display_title = "第%s章 %s" % (
            chapter_number_to_chinese(position),
            title_match.group(1).strip(),
        )
        if lines[0].strip() != display_title:
            lines[0] = display_title
            with open(path, "w", encoding="utf-8") as file_obj:
                file_obj.write("\n".join(lines))
        new_name = build_chapter_filename(
            number_match.group(1), clean_filename(display_title)
        )
        if new_name != name:
            new_path = os.path.join(standardized_dir, new_name)
            if os.path.exists(new_path):
                os.remove(new_path)
            os.replace(path, new_path)


def _chapter_text_files(chapters_dir, position):
    """返回某章号前缀下的所有正文文件（可能残留旧标题的文件）。"""
    return sorted(glob.glob(os.path.join(chapters_dir, "%03d *.txt" % position)))


def _chapter_positions_on_disk(chapters_dir):
    """列出本地真正存在的正文章号，供界面只标记成功下载的章节。"""
    positions = set()
    try:
        names = os.listdir(chapters_dir)
    except OSError:
        return []
    for name in names:
        match = re.match(r"^(\d{1,4})\s+.+\.txt$", name)
        if match and int(match.group(1)) > 0:
            positions.add(int(match.group(1)))
    return sorted(positions)


def _expected_chapter_count(scraper, series_id):
    """从系列信息文件读取总章节数；读不到返回 0。"""
    path = scraper.build_series_info_file(series_id)
    try:
        with open(path, "r", encoding="utf-8") as file_obj:
            for line in file_obj:
                if line.lstrip().startswith("章节数"):
                    digits = re.sub(r"\D", "", line)
                    return int(digits) if digits else 0
    except OSError:
        return 0
    return 0


def _load_record_map(csv_file):
    """读取 records.csv 的“章号 -> 小说 ID”映射。"""
    records = {}
    for row in load_record_rows(csv_file):
        try:
            records[int(row[0])] = str(row[1]).strip()
        except (TypeError, ValueError):
            continue
    return records


def _download_selected_and_build(scraper, url, selection, workers):
    """只下载勾选章节并单独成书，返回结果字典；失败抛 RuntimeError。

    selection 带 collectionKey 时为自动发现合集：不走系列接口，
    作品目录在 collection/collection_<key> 下。
    """
    collection_key = selection.get("collectionKey") or ""
    series_id = "" if collection_key else parse_pixiv_series_id(url)
    chapters = selection["chapters"]
    positions = [item["position"] for item in chapters]
    missing_ids = [item["position"] for item in chapters if not item["id"]]
    if missing_ids:
        raise RuntimeError("选章数据缺少小说 ID，请重新获取章节列表后再试")

    if collection_key:
        work_dir = _collection_work_dir(scraper.base_dir, collection_key)
    else:
        work_dir = scraper.build_series_output_dir(series_id)
    chapters_dir = scraper.build_chapters_dir(work_dir)
    os.makedirs(work_dir, exist_ok=True)

    # 系列信息与封面：与全本下载保持一致，供书籍信息页使用。
    series_info = initial_series_metadata(series_id or collection_key)
    if selection["title"]:
        series_info["title"] = selection["title"]
    if selection["author"]:
        series_info["author"] = selection["author"]
    if not collection_key:
        try:
            overview = scraper.fetch_series_overview(series_id)
            series_info = parse_series_overview(overview, series_id)
            try:
                scraper.download_series_cover(series_id, overview)
            except Exception as exc:
                LOGGER.warning("封面下载失败：%s", exc)
        except Exception as exc:
            LOGGER.warning("获取系列总览失败，使用章节列表中的信息：%s", exc)
    series_info["chapter_count"] = selection["total"] or len(chapters)
    if collection_key:
        info_file = os.path.join(work_dir, "collection_info.json")
        with open(info_file, "w", encoding="utf-8") as file_obj:
            json.dump(series_info, file_obj, ensure_ascii=False, indent=2)
    else:
        scraper.update_series_catalog(series_id, series_info["title"])
        scraper.save_series_info_txt(series_id, series_info)

    LOGGER.info(
        "[1/3] 下载勾选章节：共 %d 章（%s）",
        len(chapters),
        ", ".join(str(position) for position in positions),
    )
    if collection_key:
        csv_file = os.path.join(work_dir, "collection_records.csv")
        metadata_file = os.path.join(work_dir, "collection_metadata.json")
        summary_file = os.path.join(work_dir, "collection_summary.txt")
    else:
        csv_file = scraper.build_record_file("series", series_id)
        metadata_file = scraper.build_metadata_file("series", series_id)
        summary_file = scraper.build_summary_file("series", series_id)

    expected_ids = {
        item["position"]: str(item["id"]) for item in chapters
    }
    records = _load_record_map(csv_file)

    def _needs_force(item):
        files = _chapter_text_files(chapters_dir, item["position"])
        if not files:
            return False
        # 下载器只按“011 *.txt”前缀判断可复用；必须核对记录里该章
        # 确实属于当前列表中的小说，否则作者重排/插入章节后会把旧内容
        # 当成新章静默成书。
        return records.get(item["position"]) != expected_ids[item["position"]]

    def _download_one(item):
        position = item["position"]
        force = _needs_force(item)
        if force:
            LOGGER.info(
                "第%d章本地文件与当前章节列表不一致，重新下载", position
            )
        ok = scraper.download_novel(
            item["id"],
            "%03d" % position,
            output_folder=work_dir,
            csv_file=csv_file,
            metadata_file=metadata_file,
            summary_file=summary_file,
            force=force,
        )
        if ok and force:
            # 强制重下后可能同时留下旧标题与新标题的文件，只保留最新的，
            # 避免成书时按文件名排序选中旧正文。
            files = _chapter_text_files(chapters_dir, position)
            if files:
                newest = max(files, key=os.path.getmtime)
                for path in files:
                    if path != newest:
                        try:
                            os.remove(path)
                        except OSError:
                            pass
        return position, ok

    failed = []
    done = 0
    with ThreadPoolExecutor(max_workers=max(1, workers)) as pool:
        futures = [pool.submit(_download_one, item) for item in chapters]
        for future in as_completed(futures):
            position, ok = future.result()
            done += 1
            LOGGER.info("勾选章节下载进度：%d/%d", done, len(chapters))
            if not ok:
                failed.append(position)
    if failed:
        raise RuntimeError(
            "以下章节下载失败：第%s章。请检查网络或 Cookie 后重试，"
            "已下载的章节会自动跳过。"
            % "、".join(str(position) for position in sorted(failed))
        )

    # 成书前再核对一次记录，防止并发写入或旧记录让章节错位。
    records = _load_record_map(csv_file)
    mismatched = [
        position
        for position, novel_id in expected_ids.items()
        if records.get(position) != novel_id
    ]
    if mismatched:
        raise RuntimeError(
            "章节记录校验失败（第%s章）。请重新获取章节列表后再试。"
            % "、".join(str(position) for position in sorted(mismatched))
        )

    # 独立暂存目录成书，避免把之前下载的其他章节混进选章 EPUB。
    # 两个目录都放在 work_dir 直属层，封面与插图库仍可被自动找到。
    selected_src = os.path.join(work_dir, "selected_chapters_src")
    selected_std = os.path.join(work_dir, "selected_standardized")
    for directory in (selected_src, selected_std):
        if os.path.isdir(directory):
            shutil.rmtree(directory)
        os.makedirs(directory)
    for position in positions:
        matches = _chapter_text_files(chapters_dir, position)
        if not matches:
            raise RuntimeError("第%d章正文文件缺失，无法成书" % position)
        source = max(matches, key=os.path.getmtime)
        shutil.copy2(
            source, os.path.join(selected_src, os.path.basename(source))
        )

    LOGGER.info("[2/3] 标准化勾选章节")
    BatchTxtFileFormatter(selected_src, selected_std).format_all_files()
    _restore_original_chapter_numbers(selected_std, positions)

    book_title = ""
    info_path = os.path.join(selected_std, "000 书籍信息.txt")
    if os.path.isfile(info_path):
        book_title = str(parse_book_info_file(info_path).get("title") or "")
        if book_title == "未填":
            book_title = ""
    book_title = book_title or series_info["title"]
    label = _selection_label(positions)
    stem = _sanitize_output_stem(book_title, "series_%s" % (series_id or collection_key))
    stem = truncate_text_to_bytes(
        stem, 220 - len(label.encode("utf-8"))
    ).rstrip(" .")
    output_stem = stem + label
    txt_file = os.path.join(work_dir, "%s.txt" % output_stem)
    epub_file = os.path.join(work_dir, "%s.epub" % output_stem)

    LOGGER.info("[3/3] 合并 TXT 并打包 EPUB")
    merged = TxtFileMerger(
        [selected_std],
        txt_file,
        update_info=True,
    ).merge_txt_files()
    if not merged:
        raise RuntimeError("TXT 合并失败")
    built = EpubBuilder(
        [selected_std],
        epub_file,
        title=book_title or None,
        author=series_info.get("author") or None,
    ).build()
    if not built:
        raise RuntimeError("EPUB 打包失败")

    return {
        "epub": epub_file,
        "txt": txt_file,
        "title": output_stem,
        "work_dir": work_dir,
        "downloaded": positions,
    }


def run_quick(url, base_dir, cookie="", workers=2, log_path="", selection_json=""):
    """下载系列并生成 EPUB，返回 JSON 字符串。

    selection_json 为空时下载全部章节；非空时只下载其中勾选的章节，
    格式见 _parse_selection。
    """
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
        selection = _parse_selection(selection_json)
        if selection is not None:
            result = _download_selected_and_build(
                scraper,
                url,
                selection,
                workers=int(workers) if workers else 1,
            )
            LOGGER.info("选章成书完成：%s", result["epub"])
            return json.dumps(
                {"ok": True, **result},
                ensure_ascii=False,
            )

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
        downloaded = _chapter_positions_on_disk(
            scraper.build_chapters_dir(
                scraper.build_series_output_dir(result.series_id)
            )
        )
        expected = _expected_chapter_count(scraper, result.series_id)
        if expected and len(downloaded) < expected:
            LOGGER.warning(
                "系列应有 %d 章，本地只成功保存 %d 章；"
                "缺失章不会标记为已下载，可重新获取列表后补下",
                expected,
                len(downloaded),
            )
        return json.dumps(
            {
                "ok": True,
                "epub": result.epub_file,
                "txt": result.txt_file,
                "title": os.path.splitext(os.path.basename(result.epub_file))[0],
                "work_dir": result.work_dir,
                "downloaded": downloaded,
                "expected": expected,
            },
            ensure_ascii=False,
        )
    except Exception as exc:
        LOGGER.error("运行失败：%s\n%s", exc, traceback.format_exc())
        return json.dumps(_failure_payload(exc), ensure_ascii=False)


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
        return json.dumps(_failure_payload(exc), ensure_ascii=False)


# ---------- 自动发现合集（未建系列、靠标题标章号的作品） ----------

_CN_NUMBERS = {
    "零": 0, "〇": 0, "一": 1, "二": 2, "两": 2, "三": 3, "四": 4,
    "五": 5, "六": 6, "七": 7, "八": 8, "九": 9,
}
_CN_UNITS = {"十": 10, "百": 100, "千": 1000}


def _parse_chinese_number(text):
    """把一/十二/二十三/一百零五这类中文数字解析为 int，失败返回 None。"""
    if not text:
        return None
    if text.isdigit():
        return int(text)
    # “一四四”“一〇五”这类逐位写法：按位拼接，不能只取末位。
    if len(text) > 1 and all(char in _CN_NUMBERS for char in text):
        return int("".join(str(_CN_NUMBERS[char]) for char in text))
    total = 0
    current = 0
    seen = False
    for char in text:
        if char in _CN_NUMBERS:
            current = _CN_NUMBERS[char]
            seen = True
        elif char in _CN_UNITS:
            unit = _CN_UNITS[char]
            total += (current or 1) * unit
            current = 0
            seen = True
        elif char == "万":
            total = (total + current) * 10000
            current = 0
            seen = True
        else:
            return None
    return total + current if seen else None


_LEADING_CHAPTER = re.compile(
    r"^\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[、.．]\s*"
)

_CHAPTER_PATTERNS = [
    re.compile(r"第\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]"),
    re.compile(r"(?:chapter|chap\.?|episode|ep\.?)\s*([0-9]+)", re.IGNORECASE),
    re.compile(r"[（(]\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[）)]\s*$"),
    re.compile(r"篇\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*$"),
    re.compile(r"[\s\-_~～]([0-9]+)\s*$"),
]

# 与内容无关的括号后缀：比标题前先剥掉，否则短标题会因共同后缀被误认同系列
_NOISE_SUFFIX = re.compile(r"\s*[（(]\s*(?:重新上传|新)\s*[）)]\s*$")

# 序章类标题没有数字章号，按章号 0 排在正文之前。
_PROLOGUE_TITLE = re.compile(
    r"^\s*(?:序章|序言|楔子|引子|前言)(?:[\s:：·・、.．]|$)"
)


def _strip_noise_suffix(title):
    text = title or ""
    while True:
        stripped = _NOISE_SUFFIX.sub("", text)
        if stripped == text:
            return stripped
        text = stripped


def _extract_chapter_number(title):
    title = _strip_noise_suffix(title or "")
    if _PROLOGUE_TITLE.match(title):
        return 0
    leading = _LEADING_CHAPTER.match(title)
    if leading:
        if leading.group(1) == "终":
            return 10000
        number = _parse_chinese_number(leading.group(1))
        if number is not None:
            return number
    for pattern in _CHAPTER_PATTERNS:
        match = pattern.search(title)
        if match:
            if match.group(1) == "终":
                return 10000
            number = _parse_chinese_number(match.group(1))
            if number is not None:
                return number
    return None


def _extract_book_title(title):
    """从单章标题提取书名：优先《…》内文本，否则去掉章号后缀。"""
    title = _strip_noise_suffix((title or "").strip())
    bracket = re.search(r"《(.+?)》", title)
    if bracket:
        return bracket.group(1).strip()
    core = _LEADING_CHAPTER.sub("", title)
    marker = re.search(
        r"第\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]",
        core,
    )
    if marker and marker.start() >= 2:
        core = core[: marker.start()]
    else:
        for pattern in _CHAPTER_PATTERNS:
            core = pattern.sub("", core)
        core = re.split(r"[:：]", core)[0]
    core = re.sub(r"[\s\-_~～:：·・]+$", "", core).strip(" 《》【】[]()（）")
    core = _strip_noise_suffix(core).strip()
    return core or title


def _normalize_title(text):
    return re.sub(r"[\s　《》【】\[\]()（）·・:：\-_~～!！?？,，.。'\"“”‘’]", "", text or "").lower()


def _strip_chapter_markers(title):
    text = _strip_noise_suffix(title or "")
    text = _LEADING_CHAPTER.sub("", text)
    text = re.sub(
        r"第\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]",
        "",
        text,
    )
    text = re.sub(
        r"[（(]\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[）)]\s*$",
        "",
        text,
    )
    text = re.sub(
        r"篇\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*$",
        "篇",
        text,
    )
    return _strip_noise_suffix(text)


def _titles_match(book_title, candidate_title, seed_title=""):
    """候选标题是否属于同一本书。

    先比书名核心（相等/包含），再比去掉章号与（重新上传）等后缀后的
    完整标题相似度——很多散篇每章副标题都不同，只有句式相同，
    相似度约 0.35-0.5。seed_title 可传种子篇或任一已认定篇目的标题。
    """
    import difflib

    core = _normalize_title(book_title)
    candidate_core = _normalize_title(_extract_book_title(candidate_title))
    if core and candidate_core:
        if core == candidate_core:
            return True
        shorter, longer = sorted((core, candidate_core), key=len)
        if len(shorter) >= 4 and shorter in longer:
            return True
    seed = _normalize_title(_strip_chapter_markers(seed_title or book_title))
    candidate = _normalize_title(_strip_chapter_markers(candidate_title))
    if not seed or not candidate:
        return False
    return difflib.SequenceMatcher(None, seed, candidate).ratio() >= 0.35


def _collection_key(author_id, book_title):
    import hashlib

    raw = "%s|%s" % (author_id, _normalize_title(book_title))
    return hashlib.sha1(raw.encode("utf-8")).hexdigest()[:12]


def _collection_work_dir(base_dir, collection_key):
    return os.path.join(base_dir, "collection", "collection_%s" % collection_key)


def _iter_novel_items(payload):
    """从各种接口返回结构里提取小说条目 dict 列表。"""
    items = []

    def visit(node):
        if isinstance(node, dict):
            if node.get("id") and node.get("title"):
                items.append(node)
            for value in node.values():
                visit(value)
        elif isinstance(node, list):
            for value in node:
                visit(value)

    visit(payload)
    return items


def fetch_collection_chapters(url, base_dir, cookie="", log_path=""):
    """从任意一章单篇链接自动发现同系列篇目，返回勾选列表 JSON。

    流程：单篇详情拿作者与标题 → 提取书名 → 拉作者小说列表
    （profile/all 为主，标题搜索为辅）→ 标题匹配 → 解析章号排序。
    """
    try:
        os.makedirs(base_dir, exist_ok=True)
        if not log_path:
            log_path = os.path.join(base_dir, "chapter-list.log")
        _configure_logging(log_path)
        scraper_module.tqdm = _LogTqdm

        novel_id = parse_pixiv_novel_id(url)
        scraper = PixivNovelScraper(cookie=cookie, base_dir=base_dir)
        detail = scraper.request_json(
            novel_detail_url(novel_id),
            timeout=25,
            purpose="collection seed novel request",
        )
        if detail.get("error"):
            raise RuntimeError(detail.get("message") or "获取单篇信息失败")
        body = detail.get("body") or {}
        author_id = str(body.get("userId") or "").strip()
        author = str(body.get("userName") or "").strip()
        seed_title = str(body.get("title") or "").strip()
        if not author_id or not seed_title:
            raise RuntimeError("单篇信息不完整，无法自动发现同系列篇目")
        book_title = _extract_book_title(seed_title)
        if len(book_title) > 24:
            book_title = book_title[:24].rstrip(" ，、")
        LOGGER.info(
            "自动发现合集：种子 %s，书名《%s》，作者 %s(%s)",
            novel_id, book_title, author, author_id,
        )

        candidates = {}
        warnings = []

        def add_items(payload):
            for item in _iter_novel_items(payload):
                item_id = str(item.get("id") or "").strip()
                if item_id and item_id not in candidates:
                    candidates[item_id] = item

        # 主来源：作者全部作品
        try:
            profile = scraper.request_json(
                "https://www.pixiv.net/ajax/user/%s/profile/all?lang=zh" % author_id,
                timeout=25,
                purpose="author works request",
            )
            if not profile.get("error"):
                novels = (profile.get("body") or {}).get("novels") or {}
                add_items(novels)
                if isinstance(novels, dict):
                    for key, value in novels.items():
                        if str(key).isdigit() and str(key) not in candidates:
                            candidates[str(key)] = {"id": str(key)}
                        if isinstance(value, (int, str)) and str(value).isdigit():
                            candidates.setdefault(str(value), {"id": str(value)})
            else:
                message = "作者作品列表返回错误：%s" % (
                    profile.get("message") or "未知原因"
                )
                LOGGER.warning(message)
                warnings.append(message)
        except Exception as exc:
            LOGGER.warning("拉取作者作品列表失败，改用标题搜索：%s", exc)
            warnings.append("作者作品列表获取失败，可能漏掉部分篇目")

        # 作者列表可能只给 ID 没有标题，逐个补详情（上限 200 篇）
        missing = [
            item_id for item_id, item in candidates.items()
            if not str(item.get("title") or "").strip()
        ]
        if missing:
            LOGGER.info("作者作品有 %d 篇缺标题，补拉详情", len(missing))
            if len(missing) > 200:
                message = (
                    "作者作品过多，%d 篇缺标题未补全，可能漏掉部分篇目"
                    % (len(missing) - 200)
                )
                LOGGER.warning(message)
                warnings.append(message)

            def _fill(item_id):
                try:
                    data = scraper.request_json(
                        novel_detail_url(item_id),
                        timeout=25,
                        purpose="author novel detail request",
                    )
                    body = data.get("body") or {}
                    if body.get("title"):
                        candidates[item_id] = {
                            "id": item_id,
                            "title": body.get("title"),
                            "userId": body.get("userId") or author_id,
                            "userName": body.get("userName") or author,
                            "textCount": body.get("characterCount")
                            or body.get("wordCount") or 0,
                            "uploadDate": body.get("uploadDate")
                            or body.get("createDate") or "",
                        }
                except Exception as exc:
                    LOGGER.warning("补拉作品 %s 详情失败：%s", item_id, exc)

            with ThreadPoolExecutor(max_workers=4) as pool:
                list(pool.map(_fill, missing[:200]))

        # 辅来源：按书名搜索（作者列表可能不全）
        try:
            from urllib.parse import quote

            keyword = book_title[:16]
            for page in range(1, 6):
                search = scraper.request_json(
                    "https://www.pixiv.net/ajax/search/novels/%s"
                    "?word=%s&order=date_d&mode=all&p=%d&s_mode=s_tag"
                    "&type=all&lang=zh"
                    % (quote(keyword, safe=""), quote(keyword, safe=""), page),
                    timeout=25,
                    purpose="novel title search request",
                )
                if search.get("error"):
                    message = "标题搜索返回错误：%s" % (
                        search.get("message") or "未知原因"
                    )
                    LOGGER.warning(message)
                    warnings.append(message)
                    break
                data = ((search.get("body") or {}).get("novel") or {}).get("data") or []
                if not data:
                    break
                before = len(candidates)
                add_items(data)
                if len(data) < 60:
                    break
        except Exception as exc:
            LOGGER.warning("标题搜索失败：%s", exc)
            warnings.append("标题搜索失败，可能漏掉部分篇目")

        # 种子本身一定在列表里
        if novel_id not in candidates:
            candidates[novel_id] = {
                "id": novel_id,
                "title": seed_title,
                "userId": author_id,
                "userName": author,
                "textCount": body.get("characterCount") or body.get("wordCount") or 0,
                "uploadDate": body.get("uploadDate") or body.get("createDate") or "",
            }

        pool = []
        for item_id, item in candidates.items():
            item_author = str(item.get("userId") or "").strip()
            if item_author and item_author != author_id:
                continue
            title = str(item.get("title") or "").strip()
            if not title:
                continue
            pool.append(
                {
                    "id": item_id,
                    "title": title,
                    "chapterNumber": _extract_chapter_number(title),
                    "wordCount": item.get("characterCount")
                    or item.get("textCount")
                    or item.get("wordCount")
                    or 0,
                    "uploadDate": item.get("uploadDate")
                    or item.get("createDate")
                    or item.get("updateDate")
                    or "",
                }
            )

        # 先与种子篇匹配，再迭代扩散：候选与任一已认定篇目相似也算同系列。
        # 有些篇目与种子篇句式差得多（相似度低于门槛），但与相邻篇目很像。
        matched = []
        matched_ids = set()

        def _add(item):
            matched.append(item)
            matched_ids.add(item["id"])

        for item in pool:
            if item["id"] == novel_id or _titles_match(
                book_title, item["title"], seed_title
            ):
                _add(item)
        changed = True
        while changed:
            changed = False
            references = [item["title"] for item in matched]
            for item in pool:
                if item["id"] in matched_ids:
                    continue
                if any(
                    _titles_match(book_title, item["title"], reference)
                    for reference in references
                ):
                    _add(item)
                    changed = True

        if not matched:
            return json.dumps(
                {
                    "ok": False,
                    "error": "没有找到同系列篇目，请确认链接与 Cookie 是否有效",
                },
                ensure_ascii=False,
            )

        # 按章号排序；无章号的按发布时间排在后面
        matched.sort(
            key=lambda item: (
                item["chapterNumber"] is None,
                item["chapterNumber"] or 0,
                item["uploadDate"],
                item["id"],
            )
        )
        # 章号唯一时用章号作位置（保留原始章号），否则按顺序编号
        numbers = [item["chapterNumber"] for item in matched]
        # 0 是合法的序章章号，不能用真值判断；有 0 时改用顺序位置，
        # 因为格式化阶段会跳过 000 前缀（保留给书籍信息文件）。
        use_numbers = (
            all(number is not None for number in numbers)
            and len(set(numbers)) == len(numbers)
            and min(numbers) >= 1
            and max(numbers) < 10000
        )
        collection_key = _collection_key(author_id, book_title)
        work_dir = _collection_work_dir(base_dir, collection_key)
        chapters_dir = scraper.build_chapters_dir(work_dir)
        chapters = []
        for index, item in enumerate(matched):
            position = item["chapterNumber"] if use_numbers else index + 1
            chapters.append(
                {
                    "position": position,
                    "id": item["id"],
                    "title": item["title"],
                    "wordCount": item["wordCount"],
                    "uploadDate": item["uploadDate"],
                    "downloaded": scraper.chapter_file_exists(
                        chapters_dir, position
                    ),
                }
            )
        chapters.sort(key=lambda item: item["position"])

        LOGGER.info(
            "自动发现完成：《%s》共 %d 篇（候选 %d）",
            book_title, len(chapters), len(candidates),
        )
        return json.dumps(
            {
                "ok": True,
                "collectionKey": collection_key,
                "title": book_title,
                "author": author,
                "total": len(chapters),
                "chapters": chapters,
                "warnings": warnings,
            },
            ensure_ascii=False,
        )
    except Exception as exc:
        LOGGER.error("自动发现合集失败：%s\n%s", exc, traceback.format_exc())
        return json.dumps(_failure_payload(exc), ensure_ascii=False)


def run_collection(selection_json, base_dir, cookie="", workers=2, log_path=""):
    """下载勾选的合集篇目并成书，返回 JSON 字符串。"""
    try:
        os.makedirs(base_dir, exist_ok=True)
        if not log_path:
            log_path = os.path.join(base_dir, "app.log")
        _configure_logging(log_path)
        scraper_module.tqdm = _LogTqdm
        selection = _parse_selection(selection_json)
        if selection is None:
            return json.dumps(
                {"ok": False, "error": "请先查找同系列并勾选要下载的篇目"},
                ensure_ascii=False,
            )
        scraper = PixivNovelScraper(cookie=cookie, base_dir=base_dir)
        result = _download_selected_and_build(
            scraper,
            "",
            selection,
            workers=int(workers) if workers else 1,
        )
        LOGGER.info("合集成书完成：%s", result["epub"])
        return json.dumps({"ok": True, **result}, ensure_ascii=False)
    except Exception as exc:
        LOGGER.error("合集运行失败：%s\n%s", exc, traceback.format_exc())
        return json.dumps(_failure_payload(exc), ensure_ascii=False)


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
        return json.dumps(_failure_payload(exc), ensure_ascii=False)
