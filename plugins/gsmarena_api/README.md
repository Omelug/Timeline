# GSMArena Plugin

Imports phone models from [GSMArena](https://gsmarena.com) by brand name using the
[gsmarena-api](https://github.com/nordmarin/gsmarena-api) Node.js scraper.

## Setup

Clone the scraper next to the Timeline binary:

```sh
# from the directory that contains the timeline binary (e.g. target/debug/)
mkdir -p ex_tools && cd ex_tools
git clone https://github.com/nordmarin/gsmarena-api
cd gsmarena-api && npm install
```

Node.js must be available on `$PATH`.

## Usage

Enter a brand name (e.g. `Apple`, `Samsung`, `Nokia`) in the **Brand name** field and click **Import**.

The plugin searches all brands whose name or ID contains the query (case-insensitive).
Each matching brand becomes one source; each phone model becomes one event tagged `gsmarena::<brand-id>`.

Announced year is parsed from GSMArena's description field when available.
