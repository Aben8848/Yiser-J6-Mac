#!/bin/zsh
set -euo pipefail

cd "$(dirname "$0")"

swiftc -O YiserJ6Bridge.swift \
  -o YiserJ6Bridge.app/Contents/MacOS/YiserJ6Bridge \
  -framework AppKit \
  -framework IOKit \
  -framework ApplicationServices

codesign --force --sign - YiserJ6Bridge.app

echo "构建完成：$PWD/YiserJ6Bridge.app"
