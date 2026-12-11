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
cargo test --locked --test rust_export -- --ignored

# 浏览器 E2E 套件：CDP 驱动的真实 Chrome，对机器负载敏感（曾观察到 GPU/渲染
# 进程抢占时 DevTools 连接与页面等待超时的假失败）。失败自动重跑一次，
# 第二次通过即视为通过——确定性回归仍会在两次都失败时暴露。
run_suite() {
  local suite="$1"
  if python3 "$suite"; then
    return 0
  fi
  echo "↻ $suite failed once (likely load-sensitive browser run) — retrying"
  python3 "$suite"
}
run_suite tests/rust/core.py
run_suite tests/rust/mobile.py
run_suite tests/rust/contract.py --report /tmp/muke-rust-baseline.json
run_suite tests/rust/plugins.py
run_suite tests/rust/wallpapers.py
run_suite tests/rust/post-detail.py
run_suite tests/rust/external.py
run_suite tests/rust/llm.py
