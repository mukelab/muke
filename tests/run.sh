#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

python3 scripts/generate-clients.py --check
cargo fmt --check
cargo fmt --manifest-path examples/standalone-plugin/Cargo.toml --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
while IFS= read -r -d '' file; do
  node --input-type=module --check < "$file"
done < <(find frontend plugins examples/standalone-plugin/frontend -name '*.js' -print0)

# 浏览器步骤（CDP 驱动的真实 Chrome 与 rust_export 导出测试）对机器负载敏感：
# GPU/渲染进程抢占时 DevTools 连接与页面等待会超时假失败。失败自动重跑一次，
# 第二次通过即视为通过——确定性回归仍会在两次都失败时暴露。
run_retry() {
  if "$@"; then
    return 0
  fi
  echo "↻ '$*' failed once (likely load-sensitive browser run) — retrying"
  "$@"
}

run_retry cargo test --locked --test rust_export -- --ignored
run_retry python3 tests/rust/core.py
run_retry python3 tests/rust/mobile.py
run_retry python3 tests/rust/contract.py --report /tmp/muke-rust-baseline.json
run_retry python3 tests/rust/plugins.py
run_retry python3 tests/rust/wallpapers.py
run_retry python3 tests/rust/post-detail.py
run_retry python3 tests/rust/external.py
run_retry python3 tests/rust/llm.py
