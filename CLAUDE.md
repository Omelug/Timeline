# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```sh
cargo build          # compile
cargo run            # run
cargo test           # run tests
cargo clippy         # lint
cargo fmt            # format
```

## Project

Rust 2024 edition, no dependencies yet. Single binary crate (`src/main.rs`).



Create timeliene aplication:

- with databse BonsauDB
- visualization of graph
  InfoPart (generic):
  - tags (Set<Tags>)
  - name
  - description (markdown)
  -> Connection (subcalss)
    - Set<Events>
    - type (enumfrom database)
  -> Event (subcalss)
    - time (time can be only "before or after" sets of evenets, add tag #conflict if not possible show on timliene)
    - if dont have time/conflict, leave it in left navbar - filtration shoud be valid for navbar too
  
    - Tag
    - prefix (List<Tag>)
    - name
    - should be possiblre filter with prefixes like colors::(red|blue) to be more scpecific than red|blue (for all color tags like d_color::)
    
   Source (like plugin in rust program)
    - parser / mapping
    - events
    - Eexample: RSS_atom_parser
    - update_fuction
    - last_time_synced
    - deafult folder for description markdowns/ other files 
    View save (small vidow to save/load/edit view - what filter options are now visible)
- 
- I want in view possibility filter by tags, (Connection/Event), name or description, 
- it should look similar like git tree
- user shoudd have one "LocalSource" by deafult 
- click on timepoit should show description in second bar