# Timeline

Desktopová aplikace pro správu a vizualizaci časových os událostí. Postavená na [eframe/egui](https://github.com/emilk/egui) s embedded databází [BonsaiDB](https://bonsaidb.io/).

## Požadavky

- [Nix](https://nixos.org/) s aktivovanými flakes, nebo standardní NixOS
- Na non-Nix systémech: Rust (stable), pkg-config a X11/Wayland knihovny

## Nix shell

Před prvním sestavením vstup do vývojového prostředí:

```sh
nix-shell
```

Shell nastaví `LD_LIBRARY_PATH` pro Wayland/X11/GL závislosti a zpřístupní `rustup`. Všechny níže uvedené příkazy spouštěj uvnitř tohoto shellu.

## Spuštění aplikace

```sh
cargo run
```

Aplikace si při prvním spuštění vytvoří projektovou složku `/data/default` (nebo `~/timeline_data` pokud `/data` neexistuje) a otevře ji automaticky. Jinou složku lze zvolit přes **Open Project…** v horní liště.

## Sestavení

```sh
cargo build          # debug
cargo build --release
```

## Testy

```sh
cargo test
```

Testy nevyžadují display ani běžící aplikaci — logická vrstva (řazení, filtrování, CRUD operace, undo/redo) je oddělená od UI a testuje se přímo proti BonsaiDB v dočasném adresáři.

Přehled testovacích modulů:

| Modul | Co testuje |
|-------|-----------|
| `sort::tests` | Kahnův topologický sort — lineární řetěz, cyklus, diamond DAG, řazení podle času |
| `filter::tests` | Filtrování tagů (prefix, alternativy, regex), filtrování podle názvu |
| `app::tests` | CRUD událostí a spojení, undo/redo stack, ordering hrany, tagy |

## Linting a formátování

```sh
cargo clippy
cargo fmt
```

## Architektura

```
src/
├── main.rs          # vstupní bod, spustí eframe
├── model.rs         # datové typy (EventDoc, ConnectionDoc, TagDoc, …)
├── db.rs            # BonsaiDB schema a open()
├── sort.rs          # Kahnův topologický sort přes before/after DAG
├── filter.rs        # filtrování událostí a spojení
└── app/
    ├── mod.rs       # App struct, akční metody (create/delete/undo/redo), App::open()
    ├── canvas.rs    # vykreslení časové osy (egui Painter)
    ├── navbar.rs    # levý panel — seznam událostí a spojení
    ├── right_panel.rs # pravý panel — editor vybrané položky
    ├── top_bar.rs   # horní lišta
    ├── tags.rs      # správa tagů
    ├── connections.rs # správa typů spojení
    └── tests.rs     # integrační testy logické vrstvy
```

Data se ukládají do `timeline.bonsaidb` ve složce projektu.
