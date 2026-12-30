# Typed pipelines and inline tests

Save the two files below side by side. Keep the JSON schema and decoder together in `names.clot`:

```clot
type Item { name: String, active: Bool }

/// Select active names in sorted order.
pub fn names(items: List<Item>) -> List<String> {
  items | filter { item => item.active } | map { item => item.name } | sort
}

test "drops inactive entries" {
  assert names([Item { name: "old", active: false }]) == []
}

/// Load items from a JSON array.
pub fn load(file: String) -> Result<List<Item>> {
  read_file(file)? | from json
}
```

- Use `item | update { active: true }` to get another `Item` with the same name. The original stays unchanged. Each replacement must name an existing field and match its type.
- Give `from json` an expected type. Here the return annotation tells it to decode an array of records, not a single object.
- Use `?` to propagate a failed read. The final decode already returns the required result. Keep `names` independent of file and parse failures.
- Use double quotes for ANSI escapes: `"\x1b[31mHello\x1b[0m"` sets red and resets it. `\e` and `\u001b` also encode ESC. Triple-quoted strings stay literal.
- Pipe lists through `filter` before `map` when the predicate needs fields the projection discards. Sort the resulting strings, not the records.

Save `report.clot` beside `names.clot`. Relative imports resolve from the importing file, so an executable symlink looks for `names.clot` beside the target, not beside the link. Qualify public functions with the alias:

```clot
import "./names" as catalog

fn main(file: String) {
  catalog.load(file)? | catalog.names | to json
}

test "empty inventory" {
  mock catalog.load(_) => []
  assert main("missing.json")? == "[]"
  assert called catalog.load("missing.json") == 1
}
```

The mock replaces the loader for this test. `_` matches any argument; the call assertion checks the actual path and count. The mock supplies the successful payload. Because `main` propagates errors, compare `main(...)?` with a string, not `main(...)`.

Run each file's tests separately or [check the entire directory](cli.md#check-a-directory). Also exercise the real decoder with this `items.json`:

```json
[{ "name": "green", "active": true }]
```

```sh
clot test names.clot
clot test report.clot
clot run report.clot -- items.json
```

Expect `["green"]`. A missing file should fail, not produce the same output as an empty inventory.

## Extract regex groups

```clot
fn main() {
  "port=8080" | regex_captures "([a-z]+)=([0-9]+)"
}
```

The stage returns `Result<List<String>>`. The first POSIX extended match comes first, followed by its groups in opening-parenthesis order: `[port=8080, port, 8080]`. An unmatched optional group contributes `""`. No match succeeds with `[]`; an invalid pattern fails.
