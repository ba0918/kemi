#!/usr/bin/env bash
# 起動から api/review の初回応答までの時間を計測し、3 回の中央値を出す（R-VERIFY）。
set -euo pipefail

# 利用者のシェルの kemi の設定で、計測する kemi の URL と待ち受け先を変えない。
unset KEMI_BIND KEMI_PUBLIC_HOST KEMI_PORT_RANGE KEMI_NO_OPEN

if [ $# -lt 2 ]; then
  echo "usage: measure-startup.sh <fixture> <kemi-bin>" >&2
  exit 2
fi

fixture=$1
binary=$(realpath "$2")
shift 2

cd "$fixture"

# 壁時計（date）は時刻合わせで前後に飛ぶことがあり、計測値が負や数十秒になる。
# 単調増加の時計でミリ秒を取る。
now_ms() {
  perl -MTime::HiRes=clock_gettime,CLOCK_MONOTONIC \
    -e 'printf "%d\n", clock_gettime(CLOCK_MONOTONIC) * 1000'
}

times=()
for run in 1 2 3; do
  stderr_file=$(mktemp)
  start=$(now_ms)
  "$binary" --worktree --port 0 --no-open >/dev/null 2>"$stderr_file" &
  pid=$!
  url=""
  while [ -z "$url" ]; do
    url=$(grep -o 'http://[^ ]*' "$stderr_file" | head -1 || true)
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "kemi exited before serving:" >&2
      cat "$stderr_file" >&2
      exit 1
    fi
    sleep 0.01
  done
  curl -s -o /dev/null "${url}api/review"
  end=$(now_ms)
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  rm -f "$stderr_file"
  ms=$((end - start))
  times+=("$ms")
  echo "run $run: ${ms} ms" >&2
done

median=$(printf '%s\n' "${times[@]}" | sort -n | sed -n 2p)
echo "$median"
