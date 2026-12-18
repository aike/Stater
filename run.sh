#!/usr/bin/env bash
# エンジン（stater）とエディタ（lceditor）をまとめて起動する。
#   ./run.sh                     examples/demo.stater を開く
#   ./run.sh path/to/file.stater 指定したファイルを開く
# エディタのウィンドウを閉じるか Ctrl+C で、両方とも終了する。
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

# エンジンを先にビルドしておく（ビルド出力とエディタのログが混ざらないように）
cargo build --release -p stater

if [ ! -d editor/node_modules ]; then
  (cd editor && npm install)
fi

ENGINE_PID=""
cleanup() {
  if [ -n "$ENGINE_PID" ] && kill -0 "$ENGINE_PID" 2>/dev/null; then
    kill "$ENGINE_PID" 2>/dev/null || true
    wait "$ENGINE_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT INT TERM

# ステータス行はエディタのログと混ざるので出さない。エンジンのエラーはこのターミナルに出る
"$ROOT/target/release/stater" --no-status "$FILE" &
ENGINE_PID=$!
echo "run.sh: engine started (pid $ENGINE_PID): $FILE"

cd editor
LCEDITOR_OPEN="$FILE" npm run tauri dev
