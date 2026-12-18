#!/usr/bin/env bash
# エディタ（lceditor）を起動する。エンジン（stater）はエディタが別プロセスとして起動する。
#   ./run.sh                     examples/demo.stater を開く
#   ./run.sh path/to/file.stater 指定したファイルを開く
# エディタを閉じると、エンジンも終了する。
# 別に起動したエンジン（stater --serve）につなぐ場合は LCEDITOR_ENGINE=none ./run.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

FILE="${1:-examples/demo.stater}"
if [ ! -f "$FILE" ]; then
  echo "run.sh: ファイルが見つかりません: $FILE" >&2
  exit 1
fi
FILE="$(cd "$(dirname "$FILE")" && pwd)/$(basename "$FILE")"

# エディタが起動するエンジンを、最適化ありでビルドしておく
cargo build --release -p stater

# サンプル集がひとつもなければ、Dirt-Samples の入れ方を案内する
if ./target/release/stater samples list | grep -q "(none)"; then
  echo "run.sh: サンプル集がありません。sample(\"bd:3\") などを使うには: ./target/release/stater samples install dirt"
fi

if [ ! -d editor/node_modules ]; then
  (cd editor && npm install)
fi

cd editor
LCEDITOR_OPEN="$FILE" npm run tauri dev
