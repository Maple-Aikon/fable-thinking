# `bin/` — executables shipped with the fable-thinking skill

| File | What it is |
|---|---|
| `goot` | Graph-of-Operations Tool — the mechanical fan-out/fan-in engine for this protocol. |

`goot` is a **static** x86-64 Linux (musl) binary, so it runs on any x86-64
Linux box with no glibc version worries. It has no third-party dependencies
and needs only `curl` on `PATH` (for the HTTPS call to the model).

```bash
./bin/goot --help
./bin/goot selftest        # verify the install, no network needed
./bin/goot rank --scores scores.json --keep 2   # prune with no model call
./bin/goot graph --goal "<end-state>" --depth 2  # search a graph of nodes
```

Two shapes of search ship in the binary: `solve` fans out into independent
branches and merges the survivors, while `graph` searches a DAG whose nodes
are partial solutions and whose edges are `GENERATE`, `ENHANCE` and
`AGGREGATE` operations — including the `AGGREGATE` edge, where one node has
two parents. `graph` writes `graph.json`, `graph.dot` and `graph.md` next to
the answer so the search can be inspected.

Source, build script and full documentation live in `../tools/goot/`.
For macOS or another architecture, rebuild from source there and replace this
binary.

**`goot-config.json` sits next to this binary.** The first run creates it;
put the API key, the base URL and the model there. There are no key flags and
no environment variables — the file is the only place the settings come from.
It holds a secret: keep it out of version control.

The protocol-level instructions that describe *when* and *how* to use the
binary live in `../references/graph-operations.md`. The mechanical half —
`rank`, `floor`, `rubric` — runs with no API key at all; the model-backed
commands (`solve`, `score`, `merge`) need the config file, and fall back to
the offline path when it has no key or the model call fails.

`goot score --judge <file>` is the path for an agent that judges its own
branches with its own model: the file carries the six rubric dimensions per
branch, and the tool does the arithmetic and the reporting — no key, no model
call.
