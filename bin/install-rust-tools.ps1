$ErrorActionPreference = "Stop"
Write-Host "Installing cargo-audit and cargo-deny (one-time)..."
cargo install --locked cargo-audit
cargo install --locked cargo-deny
Write-Host "Done."
