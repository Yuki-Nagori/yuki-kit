#!/usr/bin/env bash
set -euo pipefail
version=1.18.0
commit=063de7e9578f82b369302001269680b4b1553359
src=${1:-sdk-build/googletest}
test "$(git -C "$src" rev-parse HEAD)" = "$commit" || { echo "Expected GoogleTest $commit" >&2; exit 1; }
test -z "$(git -C "$src" status --porcelain --untracked-files=all)" || { echo "Dirty source tree" >&2; exit 1; }
args=(-G Ninja)
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) triple=macos-arm64; export MACOSX_DEPLOYMENT_TARGET=13.0 ;;
  Linux-x86_64) triple=linux-x86_64 ;;
  MINGW*-x86_64|MSYS*-x86_64) triple=windows-x86_64; args=(-G "Visual Studio 17 2022" -A x64) ;;
  *) echo "Unsupported host" >&2; exit 1 ;;
esac
mkdir -p sdk-build/dist
work=$(mktemp -d sdk-build/run.XXXXXXXX)
prefix="$PWD/$work/install"
cmake "${args[@]}" -S "$src" -B "$work/build" -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_CXX_STANDARD=17 \
  -DBUILD_SHARED_LIBS=OFF -DBUILD_GMOCK=ON -DINSTALL_GTEST=ON -Dgtest_force_shared_crt=ON
cmake --build "$work/build" --config Release --parallel
cmake --install "$work/build" --config Release
# 上游生成的 .pc 会记录构建机的安装路径，改为从解压位置解析。
for pc in "$prefix"/lib/pkgconfig/{gtest,gtest_main,gmock,gmock_main}.pc; do
  # shellcheck disable=SC2016
  sed -e 's|^libdir=.*|libdir=${pcfiledir}/..|' \
      -e 's|^includedir=.*|includedir=${pcfiledir}/../../include|' "$pc" > "$pc.tmp"
  mv "$pc.tmp" "$pc"
done
mkdir -p "$prefix/share/licenses/GoogleTest"
cp "$src/LICENSE" "$prefix/share/licenses/GoogleTest/LICENSE"
cat > "$prefix/yuki-sdk.json" <<JSON
{
  "name": "googletest", "version": "$version", "triple": "$triple",
  "source": {"repository": "https://github.com/google/googletest", "tag": "v$version", "commit": "$commit"},
  "build_type": "Release", "cxx_standard": 17, "shared": false,
  "windows_shared_crt": true, "cmake_package": "lib/cmake/GTest/GTestConfig.cmake",
  "targets": ["GTest::gtest", "GTest::gtest_main", "GTest::gmock", "GTest::gmock_main"],
  "license": "BSD-3-Clause", "license_file": "share/licenses/GoogleTest/LICENSE"
}
JSON
cmake -DPKG_ROOT="$prefix" -DPKG_NAME=googletest -DPKG_VERSION="$version" \
  -DPKG_TRIPLE="$triple" -DPKG_DIST="$PWD/$work" -P tools/sdk/package.cmake
asset="googletest-$version-$triple"
test "$(wc -c < "$work/$asset.sha256")" -eq 65
test "$(cmake -E sha256sum "$work/$asset.tar.gz" | cut -d' ' -f1)" = "$(cat "$work/$asset.sha256")"
# Move the install tree out of the way so absolute references cannot mask a broken archive.
mv "$prefix" "$work/original"
mkdir "$work/extracted"
tar -xzf "$work/$asset.tar.gz" -C "$work/extracted"
cmake "${args[@]}" -S tools/sdk/selfcheck/googletest -B "$work/check" \
  -DCMAKE_BUILD_TYPE=Release -DSDK_ROOT="$PWD/$work/extracted"
cmake --build "$work/check" --config Release --parallel
ctest --test-dir "$work/check" -C Release --output-on-failure
cp "$work/$asset.tar.gz" "$work/$asset.sha256" sdk-build/dist/
