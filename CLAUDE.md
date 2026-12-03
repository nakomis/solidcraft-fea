# solidcraft-fea (Hotspot)

A SolidCraft plugin that shows FEA results (CalculiX first) as colour maps on the design.
Purr project: **SFEA**. Original brief: `docs/brief.md`. Engine abstraction: `docs/architecture/engines.md`.

## Stack

- Rust, compiled to a WebAssembly component (`wasm32-unknown-unknown` + `wasm-tools component new`).
- SolidCraft plugin WIT is copied from upstream `crates/craft-plugin/wit/plugin.wit` into
  `plugin/hotspot-src/wit/`. Upstream guide: `docs/book/src/dev/plugins.md` in tangency-labs/solidcraft.
- `solidcraft-cli plugin check|test` (in `/Applications/SolidCraft.app/Contents/MacOS/`) checks and tests the package.

## Rules (SolidCraft's house rules — this code is meant to be offered upstream)

- Licence MIT OR Apache-2.0. Permissive dependencies only; note new ones in the PR.
- **Clean-room:** never read GPL/LGPL/AGPL source — that includes CalculiX and FreeCAD. Write the
  `.frd`/`.inp` readers from the published format descriptions and sample files only. Running those
  tools for reference values is fine.
- **Never crash:** no `unwrap`, `expect`, `panic!` or slice indexing on input-derived data outside tests;
  return `Result`; unsupported cases return a "not supported yet: …" error. `unsafe_code = "forbid"`.
  Clippy with `-D warnings`; `print_stderr = "deny"`.
- Use SolidCraft's glossary terms in labels and messages. British English.

## Layout

- `crates/hotspot-core` — neutral `ResultModel`, `ResultReader` trait, quantities, surface, bands, glTF. No wasm deps.
- `crates/hotspot-frd` — CalculiX reader.
- `crates/hotspot-study` — engine-neutral study description (serde JSON) and selector matching.
- `crates/hotspot-solve` — `Engine` trait, `ToolRunner`, summary, and the Gmsh + CalculiX engine
  (`hotspot solve`). Gmsh/ccx are processes, never linked; found via `HOTSPOT_GMSH`/`HOTSPOT_CCX`,
  `PATH`, then FreeCAD's bundle. Manual pages relied on: `docs/formats/gmsh-calculix.md`.
- `plugin/hotspot-src` — plugin crate; `plugin/hotspot` — the package (`plugin.json`, `tests/`).

## Testing

- `cargo test --workspace` (native) and `cargo clippy --workspace --all-targets -- -D warnings`.
- Plugin: build the component, then `solidcraft-cli plugin check plugin/hotspot` and `solidcraft-cli plugin test plugin/hotspot`.
- 70% coverage minimum on the native crates.

## SolidCraft instances

Martin may have another agent driving SolidCraft on port 27878. This project's MCP server is
`solidcraft-hotspot` → port 27879 (`solidcraft --new-instance --control 27879`). Never use the
plain `solidcraft` MCP from this project. `play/` (gitignored) holds throw-away design copies.

## Sample data

`~/repos/nakomis/cat-pole/fea/work/<run>/` holds `Mesh.frd`, `Mesh.inp`, `Mesh.dat` (gitignored there).
Recommended run: `v8r90_carpet0.5_front`.

## Architecture diagrams

Source: `docs/architecture/solidcraft-fea.drawio` — SVG auto-regenerated on commit by `.githooks/pre-commit`.

To activate the hook after cloning:
```bash
git config core.hooksPath .githooks
```
