# solidcraft-fea — Hotspot: FEA results as heat maps on your SolidCraft design

<img src="docs/logo.png" alt="Hotspot logo" width="200" align="right"/>

## Support

If you find this useful, please consider buying me a coffee:

[![Donate with PayPal](https://www.paypalobjects.com/en_GB/i/btn/btn_donate_SM.gif)](https://www.paypal.com/donate?hosted_button_id=Q3BESC73EWVNN&custom=solidcraft-fea)

## Table of Contents

<!-- toc -->

- [What it is](#what-it-is)
- [Repository Layout](#repository-layout)
- [Licence](#licence)
- [Architecture Diagrams](#architecture-diagrams)
- [Support](#support)

<!-- tocstop -->

## What it is

**Hotspot** is a plugin for [SolidCraft](https://github.com/tangency-labs/solidcraft) that loads
the results of a finite-element analysis and shows them on the design as a colour map of stress or
displacement, in place on the part. It makes it obvious where a part is working hard and where
material can come off.

The first engine supported is [CalculiX](http://www.calculix.de/) (`.frd` results, with the `.inp`
solver input to tell the parts apart). Results are read into an engine-neutral model, so other
engines can be added as readers without touching the rest: see
[docs/architecture/engines.md](docs/architecture/engines.md).

Status: early. The original brief is in [docs/brief.md](docs/brief.md).

## Repository Layout

| Path | What |
|---|---|
| `crates/hotspot-core/` | Engine-neutral result model, derived quantities, surface extraction, banding, glTF writer |
| `crates/hotspot-frd/` | CalculiX `.frd` / `.inp` reader |
| `plugin/hotspot-src/` | The SolidCraft plugin crate (WebAssembly component) |
| `plugin/hotspot/` | The plugin package: `plugin.json`, tests; the built `.wasm` lands here |
| `docs/` | Brief and architecture notes |

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT licence](LICENSE-MIT)
at your option, the same as SolidCraft.

## Architecture Diagrams

`docs/architecture/solidcraft-fea.drawio` is the source for the architecture diagram.
The SVG is auto-regenerated on commit by the pre-commit hook in `.githooks/pre-commit`.

To activate the hook after cloning:

```bash
git config core.hooksPath .githooks
```

## Support

If you find this useful, please consider buying me a coffee:

[![Donate with PayPal](https://www.paypalobjects.com/en_GB/i/btn/btn_donate_SM.gif)](https://www.paypal.com/donate?hosted_button_id=Q3BESC73EWVNN&custom=solidcraft-fea)
