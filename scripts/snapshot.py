"""将已关闭的 Prometheus 库投影为 Olympus 只读快照。"""
import argparse
from contextlib import closing
import os
from pathlib import Path
import sqlite3
import stat
import tempfile
from urllib.parse import parse_qsl, urlsplit


class Refused(Exception):
    pass


# 只使用仍有效的任职、方向和公告，按引用保留出处。
FACTS = """
WITH active AS (
    SELECT a.person,a.dept,a.proof
    FROM affiliations a JOIN supervisors s ON s.id=a.person
    JOIN departments d ON d.id=a.dept JOIN institutions i ON i.id=d.school
    WHERE a.end IS NULL
), topics AS (
    SELECT t.person,t.topic,t.proof
    FROM supervisor_topics t JOIN research_topics r ON r.id=t.topic
    WHERE t.end IS NULL AND t.person IN (SELECT person FROM active)
), notices AS (
    SELECT p.id,p.dept,p.name,p.entry_year,p.proof FROM admission_programs p
    WHERE p.dept IN (SELECT dept FROM active) {current}
), proofs(id) AS (
    SELECT proof FROM active UNION SELECT proof FROM topics UNION SELECT proof FROM notices
)
"""

TABLES = {
    "institutions": (
        "id INTEGER PRIMARY KEY,name TEXT",
        "SELECT id,name FROM institutions WHERE id IN "
        "(SELECT school FROM departments WHERE id IN (SELECT dept FROM active))",
    ),
    "departments": (
        "id INTEGER PRIMARY KEY,school INTEGER,name TEXT",
        "SELECT id,school,name FROM departments WHERE id IN (SELECT dept FROM active)",
    ),
    "supervisors": (
        "id TEXT PRIMARY KEY,name TEXT",
        "SELECT id,name FROM supervisors WHERE id IN (SELECT person FROM active)",
    ),
    "affiliations": (
        "person TEXT,dept INTEGER,proof INTEGER,end TEXT",
        "SELECT person,dept,proof,NULL FROM active",
    ),
    "research_topics": (
        "id INTEGER PRIMARY KEY,name TEXT",
        "SELECT id,name FROM research_topics WHERE id IN (SELECT topic FROM topics)",
    ),
    "supervisor_topics": (
        "person TEXT,topic INTEGER,proof INTEGER,end TEXT",
        "SELECT person,topic,proof,NULL FROM topics",
    ),
    "admission_programs": (
        "id INTEGER PRIMARY KEY,dept INTEGER,name TEXT,entry_year INTEGER,proof INTEGER",
        "SELECT id,dept,name,entry_year,proof FROM notices",
    ),
    "evidence": (
        "id INTEGER PRIMARY KEY,source INTEGER",
        "SELECT id,source FROM evidence WHERE id IN (SELECT id FROM proofs)",
    ),
    "source_documents": (
        "id INTEGER PRIMARY KEY,source_title TEXT,source_url TEXT,publication_date TEXT",
        "SELECT id,source_title,source_url,publication_date FROM source_documents "
        "WHERE id IN (SELECT source FROM evidence WHERE id IN (SELECT id FROM proofs))",
    ),
}
for table in ("cohort_supervisors", "directory_faculty"):
    TABLES[table] = (
        "program INTEGER,person TEXT",
        f"SELECT DISTINCT c.program,c.person FROM {table} c JOIN notices n ON c.program=n.id "
        "JOIN active a ON a.person=c.person AND a.dept=n.dept",
    )


def exists(path):
    try:
        path.lstat()
        return True
    except FileNotFoundError:
        return False


def local_path(path):
    if ".." in path.parts or str(path).startswith(("//", "\\\\")):
        raise Refused("请指定不含上级跳转的本地路径。")
    path = path.absolute()
    if os.name == "nt" and (len(path.drive) != 2 or ":" in str(path)[2:]):
        raise Refused("只支持本地盘符路径。")
    return path


def check_path(path, target=False):
    for directory in reversed(path.parents):
        info = directory.lstat()
        if not stat.S_ISDIR(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise Refused("路径含链接、重解析点或非目录。")
        if target and (exists(directory / ".git") or (
            exists(directory / "HEAD") and exists(directory / "objects") and exists(directory / "refs")
        )):
            raise Refused("目标必须在 Git 工作树和仓库之外。")
    if target and exists(path):
        raise Refused("目标已存在，拒绝覆盖。")
    if any(exists(Path(str(path) + suffix)) for suffix in ("-wal", "-shm", "-journal")):
        raise Refused("发现事务文件。请正常关闭服务或使用一致性备份，不要手工删除日志。")


def source_stamp(path):
    check_path(path)
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise Refused("源必须是独立的常规文件，不得使用链接。")
    with path.open("rb") as f:
        header = f.read(20)
    if header[:16] != b"SQLite format 3\x00" or header[18:20] not in (b"\x01\x01", b"\x02\x02"):
        raise Refused("源不是支持的 SQLite 数据库。")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def authorize(source):
    source.executescript("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA query_only=ON;")
    if source.execute("PRAGMA trusted_schema").fetchone() != (0,):
        raise Refused("请使用带 SQLite 3.31 或更新版本的 Python。")
    fields = {name: {col.split()[0] for col in ddl.split(",")}
              for name, (ddl, _) in TABLES.items()}
    fields["superseded_notices"] = {"proof"}
    optional = {"cohort_supervisors", "directory_faculty", "superseded_notices"}
    for name in list(fields):
        row = source.execute(
            "SELECT type,rootpage FROM main.sqlite_schema WHERE name=? COLLATE NOCASE", (name,)
        ).fetchone()
        if not row and name in optional:
            del fields[name]
            continue
        if not row or row[0] != "table" or row[1] < 1:
            raise Refused("源库缺少必需的普通表。")
        columns = list(source.execute(f"PRAGMA main.table_xinfo({name})"))
        if any(col[6] for col in columns) or not fields[name].issubset({col[1] for col in columns}):
            raise Refused("源表缺少必要字段或包含生成列。")

    def allow(action, table, column, schema, context):
        if action == sqlite3.SQLITE_SELECT:
            return sqlite3.SQLITE_OK
        if action == sqlite3.SQLITE_READ and table in fields:
            # 仅校验关联行存在时，SQLite 上报空列名。
            if (column == "" and schema in (None, "main")) or (schema == "main" and column in fields[table]):
                return sqlite3.SQLITE_OK
        return sqlite3.SQLITE_DENY

    source.set_authorizer(allow)
    return fields


def safe_url(value):
    if not isinstance(value, str) or any(c.isspace() or not c.isprintable() for c in value):
        return None
    try:
        parts = urlsplit(value)
        if parts.scheme not in ("https", "http") or not parts.hostname or parts.username is not None:
            return None
        for key, _ in parse_qsl(parts.query, keep_blank_values=True):
            if any(k in key.lower() for k in ("token", "key", "auth", "password", "sign", "session", "secret", "credential")):
                return None
        return parts._replace(fragment="").geturl()
    except ValueError:
        return None


def project(source, output):
    fields = authorize(source)
    current = ""
    if "superseded_notices" in fields:
        current = "AND NOT EXISTS (SELECT 1 FROM superseded_notices x WHERE x.proof=p.proof)"
    facts = FACTS.format(current=current)
    output.executescript("PRAGMA temp_store=MEMORY; PRAGMA journal_mode=MEMORY; BEGIN;")
    for table, (ddl, query) in TABLES.items():
        if table not in fields:
            continue
        output.execute(f"CREATE TABLE {table} ({ddl})")
        rows = source.execute(facts + query)
        params = ",".join("?" for _ in rows.description)
        if table == "source_documents":
            rows = ((doc, title, safe_url(url), date) for doc, title, url, date in rows)
        output.executemany(f"INSERT INTO {table} VALUES ({params})", rows)
    output.commit()
    if output.execute("PRAGMA quick_check").fetchone() != ("ok",):
        raise Refused("快照未通过完整性检查。")


def snapshot(src, dst):
    src, dst = local_path(src), local_path(dst)
    check_path(dst, target=True)
    before = source_stamp(src)
    uri = src.as_uri() + "?mode=ro&immutable=1"
    fd, name = tempfile.mkstemp(prefix=".olympus-snapshot-", dir=dst.parent)
    temp = Path(name)
    os.close(fd)
    created = temp.lstat()
    try:
        with closing(sqlite3.connect(uri, uri=True, timeout=0)) as source:
            with closing(sqlite3.connect(temp.as_uri() + "?mode=rw", uri=True)) as output:
                project(source, output)
        if before != source_stamp(src):
            raise Refused("源库在读取期间发生变化，请停止写入后重试。")
        check_path(dst, target=True)
        if not os.path.samestat(created, temp.lstat()):
            raise Refused("临时文件已变化，未保存快照。")
        # 发布时保留目标不存在的原子检查。
        if os.name == "nt":
            os.rename(temp, dst)
        else:
            os.link(temp, dst, follow_symlinks=False)
    finally:
        if exists(temp) and os.path.samestat(created, temp.lstat()):
            temp.unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="请先正常关闭服务并确认事务已完整合并。若仍有事务文件，请用源应用生成一致性备份，切勿单独复制活动库主文件或删除日志。",
    )
    parser.add_argument("source", type=Path, help="已关闭的本地源库或一致性备份")
    parser.add_argument("target", type=Path, help="工作树外已有目录中的新文件")
    args = parser.parse_args()
    try:
        snapshot(args.source, args.target)
    except Refused as exc:
        parser.exit(2, f"{exc}\n")
    except sqlite3.Error:
        parser.exit(3, "SQLite 源库不兼容或读取失败，未发布快照。\n")
    except OSError:
        parser.exit(4, "文件操作失败，请核对路径、权限和剩余空间。\n")
    print("快照已生成。请将它保存在私人工作区。")
