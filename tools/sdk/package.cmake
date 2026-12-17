# SDK 制品打包：把安装树打成带 triple 的归档并生成 SHA256。
#
# 用法：cmake -DPKG_ROOT=<安装树> -DPKG_NAME=vtk -DPKG_VERSION=9.7.0
#       -DPKG_TRIPLE=macos-arm64 -DPKG_DIST=<输出目录> -P package.cmake
# 产物：<PKG_DIST>/<name>-<version>-<triple>.tar.gz 与 .sha256。
#
# 归档内容为平铺布局（include/、lib/ 等直接位于归档根），解包后即安装树。

if(NOT DEFINED PKG_ROOT OR NOT DEFINED PKG_DIST)
  message(FATAL_ERROR "package 需要 -DPKG_ROOT 与 -DPKG_DIST")
endif()
foreach(_key PKG_NAME PKG_VERSION PKG_TRIPLE)
  if(NOT DEFINED ${_key})
    message(FATAL_ERROR "package 需要 -D${_key}")
  endif()
endforeach()

file(MAKE_DIRECTORY "${PKG_DIST}")
set(_archive "${PKG_DIST}/${PKG_NAME}-${PKG_VERSION}-${PKG_TRIPLE}.tar.gz")
execute_process(
  # "." 打包含 ./include 等条目；解包后即平铺安装树。
  COMMAND "${CMAKE_COMMAND}" -E tar czf "${_archive}" .
  WORKING_DIRECTORY "${PKG_ROOT}"
  RESULT_VARIABLE _result)
if(NOT _result EQUAL 0)
  message(FATAL_ERROR "打包失败（退出码 ${_result}）：${_archive}")
endif()
file(SHA256 "${_archive}" _sha)
# 固定为 64 个十六进制字符加 LF，跨平台消费时不会残留 CR。
file(CONFIGURE OUTPUT "${PKG_DIST}/${PKG_NAME}-${PKG_VERSION}-${PKG_TRIPLE}.sha256"
     CONTENT "@_sha@\n" @ONLY NEWLINE_STYLE UNIX)
message(STATUS "package：${_archive}（SHA256 ${_sha}）")
