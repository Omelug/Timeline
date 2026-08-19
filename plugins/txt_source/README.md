# TXT Source Plugin

Imports events and connections from a plain-text file.

## File format

```
Source: <source_name>, <source_id>
# Lines starting with # are comments and are skipped
Event:<event_name>	<time>	<tags>
Conn:<connection_name>	<time>	<tags>
```

### First line

Must be `Source: <name>, <id>`:
- `<source_name>` — human-readable name shown in the UI
- `<source_id>` — stable identifier (e.g. a feed URL or file path); used to match existing sources on re-import

### Data lines

Fields are separated by **tab** (`\t`).

| Prefix  | Field 1    | Field 2 (optional) | Field 3 (optional)          |
|---------|-----------|--------------------|-----------------------------|
| `Event:` | event name | time               | comma-separated tag paths   |
| `Conn:`  | conn name  | time               | comma-separated tag paths   |

**Time format**: `YYYY-MM-DD HH:MM` or `YYYY-MM-DD`. Leave empty (two consecutive tabs) to omit.

**Tag paths**: hierarchical tags using `::` separator, e.g. `category::subcategory`. Multiple tags comma-separated.

### Example

```
Source: My Timeline, my-timeline-v1
# This is a comment
Event:Battle of Hastings	1066-10-14	history::medieval,war
Event:Moon Landing	1969-07-20 20:17	history::modern,space
Conn:Space Race		history::modern,space
```
