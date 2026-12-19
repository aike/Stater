#!/usr/bin/env bash
# エディタ（lceditor）を起動する。エンジン（stater）はエディタが別プロセスとして起動する。
#   ./run.sh                     前回最後に開いていたファイルを開く（初回は新規の文書）
#   ./run.sh path/to/file.stater 指定したファイルを開く
# エディタを閉じると、エンジンも終了する。
# 別に起動したエンジン（stater --serve）につなぐ場合は LCEDITOR_ENGINE=none ./run.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

FILE="${1:-}"
if [ -n "$FILE" ]; then
  if [ ! -f "$FILE" ]; then
    echo "run.sh: ファイルが見つかりません: $FILE" >&2
    exit 1
  fi
  FILE="$(cd "$(dirname "$FILE")" && pwd)/$(basename "$FILE")"
fi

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
# ファイルを指定しなければ、エディタが前回のファイル（初回は新規の文書）を開く
LCEDITOR_OPEN="$FILE" npm run tauri dev
