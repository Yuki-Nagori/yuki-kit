"""在 macOS 临时目录运行 CMake/Ninja 回归。只控制 Clang 模块缓存。"""

import json
import os
from pathlib import Path
from statistics import median
import subprocess
import tempfile
import time


PUBLISH = Path("target/release/examples/database_bench").resolve()
CMAKE = """cmake_minimum_required(VERSION 3.24)
project(probe LANGUAGES CXX)
configure_file(version.in version.h COPYONLY)
add_executable(probe main.cpp helper.cpp)
target_include_directories(probe PRIVATE . "${CMAKE_CURRENT_BINARY_DIR}")
target_compile_options(probe PRIVATE -fmodules -fcxx-modules -fimplicit-module-maps
    "-fmodules-cache-path=${CMAKE_CURRENT_BINARY_DIR}/modules")
set_source_files_properties(helper.cpp PROPERTIES COMPILE_DEFINITIONS "FLAG=${FLAG}")
"""
MAIN = """#include "common.h"
#include "version.h"
#include <base.h>
int helper();
int main() { return helper() + COMMON + VERSION + BASE; }
"""
HELPER = """#include "common.h"
#include <base.h>
int helper() { return COMMON + FLAG + BASE + %d; }
"""


def run(*args):
    start = time.monotonic_ns()
    with subprocess.Popen(args, stdout=subprocess.DEVNULL) as child:
        _, status, usage = os.wait4(child.pid, 0)
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, args)
    return (time.monotonic_ns() - start) / 1e6, usage.ru_maxrss / 2**20


def trial(root, warm):
    build = root / "build"
    cache = build / "modules"
    log = build / ".ninja_log"
    source = build / "compile_commands.json"
    published = root / "published.json"
    (root / "CMakeLists.txt").write_text(CMAKE)
    (root / "main.cpp").write_text(MAIN)
    (root / "module.modulemap").write_text('module Base { header "base.h" export * }')
    (root / "base.h").write_text("#define BASE 1\n")
    (root / "helper.cpp").write_text(HELPER % 0)
    (root / "common.h").write_text("#define COMMON 1\n")
    (root / "version.in").write_text("#define VERSION 1\n")
    ninja = ["ninja", "-C", build, "-j2"]

    def configure(flag):
        return run("cmake", "-S", root, "-B", build, "-G", "Ninja",
                   "-DCMAKE_CXX_COMPILER=/usr/bin/clang++",
                   "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON", f"-DFLAG={flag}")

    # 预热使用同一路径和编译选项，随后仅保留模块缓存，重新配置全新构建树。
    if warm:
        for flag in (1, 0):
            configure(flag)
            run(*ninja)
        build.rename(root / "seed")
        build.mkdir()
        (root / "seed/modules").rename(cache)

    def modules():
        return {p: (p.stat().st_ino, p.stat().st_mtime_ns) for p in cache.rglob("Base-*.pcm")}

    seeded = modules()
    assert bool(seeded) == warm
    both = ["helper.cpp.o", "main.cpp.o"]
    cases = [
        ("clean", both, 5), ("empty", [], 5), ("source", both[:1], 6),
        ("header", both, 8), ("generated", both[1:], 9), ("flag", both[:1], 10),
    ]
    for name, objects, answer in cases:
        if not warm and cache.exists():
            cache.rename(root / f"saved-{name}")
        if name == "source":
            (root / "helper.cpp").write_text(HELPER % 1)
        elif name == "header":
            (root / "common.h").write_text("#define COMMON 2\n")
        elif name == "generated":
            (root / "version.in").write_text("#define VERSION 2\n")

        config_ms, config_rss = configure(int(name == "flag"))
        offset = log.stat().st_size if log.exists() else 0
        _, build_rss = run(*ninja)
        with log.open("rb") as stream:
            stream.seek(offset)
            rows = [line.decode().split("\t") for line in stream if not line.startswith(b"#")]
        outputs = sorted(Path(row[3]).name for row in rows)
        assert outputs == objects + (["probe"] if objects else []), (name, outputs)
        assert subprocess.run([build / "probe"], check=False).returncode == answer
        if warm:
            assert modules() == seeded, "暖缓存发生了重建"
        else:
            assert bool(modules()) == bool(objects)
        old = published.stat() if published.exists() else None
        _, publish_rss = run(PUBLISH, "publish", source, published)
        new = published.stat()
        changed = old is None or old.st_ino != new.st_ino
        assert changed == (name in ("clean", "flag"))
        assert changed or old.st_mtime_ns == new.st_mtime_ns
        assert json.loads(source.read_bytes()) == json.loads(published.read_bytes())
        times = [sum(int(r[1]) - int(r[0]) for r in rows if (r[3] == "probe") == link)
                 for link in (False, True)]
        yield name, [config_ms, *times, len(objects), int(bool(objects)), int(changed),
                     max(config_rss, build_rss, publish_rss)]

    # 单独检查不显式运行 CMake 时，Ninja 也会重新生成头文件并链接新结果。
    (root / "version.in").write_text("#define VERSION 3\n")
    run(*ninja)
    assert subprocess.run([build / "probe"], check=False).returncode == 11


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("需要启用 Python 断言")
    print("cache case config_ms compile_ms link_ms compiles links updates peak_MiB")
    samples = {}
    for repeat in range(3):
        for warm in (False, True) if repeat % 2 == 0 else (True, False):
            with tempfile.TemporaryDirectory(prefix="kit native ") as tmp:
                for case, values in trial(Path(tmp), warm):
                    samples.setdefault(("warm" if warm else "cold", case), []).append(values)
    for key, rows in samples.items():
        print(*key, *(round(median(column), 3) for column in zip(*rows)))
