# Selected workspace and short commands


Select a directory containing channels.toml once:

```sh
kyubi workspace use "$HOME/kyubi-batch-demo"
kyubi workspace current
kyubi open
kyubi export review.xlsx
kyubi import review.xlsx             # preview only
kyubi import review.xlsx --save      # retain for the TUI
kyubi import review.xlsx --yes       # apply the combined revision
kyubi check                         # check the actual active bundle, no guessed filename
kyubi run
kyubi read --last 10
kyubi verify
```

These shortcuts call the existing workspace and mapping implementations. The
long-form commands remain available. A selected workspace applies from any shell
directory and prints its directory on stderr. Workbook filenames remain relative
to the shell's current directory. Explicit --config bypasses the selection;
explicit --state overrides its state directory. `workspace forget` clears only
the selection, never the project or its data.

The selection lives in XDG_CONFIG_HOME/kyubi/active-workspace.json, or
HOME/.config/kyubi/active-workspace.json. Selection requires absolute runtime
state and log directories so changing shell directories cannot select another
log. Existing explicit --config commands retain their existing path semantics.
The executable must be on PATH to invoke it as `kyubi`.

Runtime certificate, credential and other `_file`/`_dir` references also require
absolute paths. Selection and every subsequent command validate portability; an
invalid or missing selected configuration fails rather than falling back to the
current shell directory's data. The ontology path already resolves relative to
its configuration file.
