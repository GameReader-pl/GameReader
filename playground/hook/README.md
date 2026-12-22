# Hook playground

Osobna aplikacja konsolowa do testowania `plugin.dll` przez istniejące crate’y
`gr-hook` i `gr-core`. Windows, gry x86 i x64. Nie wymaga paczki `.gr` ani Tauri.

Z katalogu głównego repozytorium:

```powershell
# Jednorazowo przygotuj runtime i injectory:
cargo run -p xtask -- build-hook

# Zbuduj plugin, np. dla Well Dweller:
cargo build -p gr-hook-plugin-well-dweller --target x86_64-pc-windows-msvc

# Uruchom grę i sprawdź jej PID:
Get-Process WellDweller | Select-Object Id, ProcessName

# Wstaw właściwy PID:
cargo run --manifest-path playground/hook/Cargo.toml -- --pid 1234 --plugin target/x86_64-pc-windows-msvc/debug/well_dweller_plugin_x64.dll
```

Napisy są wypisywane na stdout, logi i błędy na stderr. `stop` rozłącza konsolę,
`start` podłącza ją ponownie, `quit` lub Ctrl+C kończy program. Możesz wskazać własne
runtime/injectory przez `--resources <katalog-z-runtime-i-injectors>`.

Program tworzy kopię DLL w `playground/hook/target/snapshots/<GUID>/plugin.dll`,
dzięki czemu możesz przebudować plik źródłowy. **Nową wersję pluginu testuj po restarcie
gry**: istniejący runtime zachowuje pierwszy załadowany plugin. `start` nie przeładowuje
DLL. Kopie możesz usunąć po zamknięciu gry.

Instrukcje dla agentów AI i szczegóły automatyzacji: [AGENTS.md](AGENTS.md).
