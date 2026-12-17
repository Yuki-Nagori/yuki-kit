# GoogleTest + GoogleMock 1.18.0

同一份静态 SDK 包含四个 CMake 目标。按项目选择一个即可。库采用 C++17、Release，Windows 使用 MSVC x64 和共享 CRT（/MD）。

| 测试程序 | 自己写 main | 使用库提供的 main |
|---|---|---|
| 仅 GoogleTest | `GTest::gtest` | `GTest::gtest_main` |
| 需要 GoogleMock 和 GoogleTest | `GTest::gmock` | `GTest::gmock_main` |

自定义入口依次调用 `testing::InitGoogleTest(&argc, argv)` 或 `testing::InitGoogleMock(&argc, argv)`，再返回 `RUN_ALL_TESTS()`。使用带 `_main` 的目标时无需写入口。

## 下载与使用

在 Bash 中选择一个平台名。macOS 13+ 用 `macos-arm64`，Ubuntu 24.04 构建的 Linux 包用 `linux-x86_64`，Visual Studio 2022 用 `windows-x86_64`。

```bash
set -euo pipefail
triple=macos-arm64
base=googletest-1.18.0-$triple
url=https://github.com/Yuki-Nagori/yuki-kit/releases/download/sdk-googletest-1.18.0
curl -fLO "$url/$base.tar.gz"
curl -fLO "$url/$base.sha256"
test "$(cmake -E sha256sum "$base.tar.gz" | cut -d' ' -f1)" = "$(cat "$base.sha256")"
mkdir "$base"
tar -xzf "$base.tar.gz" -C "$base"
cmake -S . -B build -DGTest_DIR="$PWD/$base/lib/cmake/GTest" -DCMAKE_BUILD_TYPE=Release
```

长期使用时把首次核验的 SHA-256 固定在消费项目中。解包根目录含 `include/`、`lib/`、`yuki-sdk.json` 和 `share/licenses/GoogleTest/LICENSE`。

```cmake
include(CTest)
if(BUILD_TESTING)
  find_package(GTest 1.18.0 EXACT CONFIG REQUIRED)
  add_executable(unit_tests tests.cpp)
  target_link_libraries(unit_tests PRIVATE GTest::gmock_main)
  add_test(NAME unit_tests COMMAND unit_tests)
endif()
```

## 维护

[上游 v1.18.0](https://github.com/google/googletest/releases/tag/v1.18.0) 固定在 `063de7e9578f82b369302001269680b4b1553359`，许可证为 BSD-3-Clause。仓库根目录执行以下命令可在本机复现当前平台打包。使用 CMake 3.22+，macOS 和 Linux 需要 Ninja，Windows 从 Git Bash 调用 Visual Studio 2022。

```bash
git clone --depth 1 --branch v1.18.0 https://github.com/google/googletest.git sdk-build/googletest
bash tools/sdk/googletest.sh
```

脚本移开安装树后解压归档，分别编译、链接和运行四种程序。通过后才复制到 `sdk-build/dist`。更新版本时同步修改 workflow 和脚本中的版本与 SHA、自检中的精确版本、发布说明和 README。手动触发 `sdk-googletest.yml` 默认只生成 Actions 制品。在 main 上选择 publish 后，三平台全部通过才创建新 Release。已有标签禁止覆盖。
