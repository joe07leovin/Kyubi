# Selected workspace and short commands


Select a directory containing channels.toml once:

```sh
selvedge workspace use "$HOME/selvedge-batch-demo"
selvedge workspace current
selvedge open
selvedge export review.xlsx
selvedge import review.xlsx             # preview only
selvedge import review.xlsx --save      # retain for the TUI
selvedge import review.xlsx --yes       # apply the combined revision
selvedge check                         # check the actual active bundle, no guessed filename
selvedge run
selvedge read --last 10
selvedge verify
```

These shortcuts call the existing workspace and mapping implementations. The
long-form commands remain available. A selected workspace applies from any shell
directory and prints its directory on stderr. Workbook filenames remain relative
to the shell's current directory. Explicit --config bypasses the selection;
explicit --state overrides its state directory. `workspace forget` clears only
the selection, never the project or its data.

The selection lives in XDG_CONFIG_HOME/selvedge/active-workspace.json, or
HOME/.config/selvedge/active-workspace.json. Selection requires absolute runtime
state and log directories so changing shell directories cannot select another
log. Existing explicit --config commands retain their existing path semantics.
The executable must be on PATH to invoke it as `selvedge`.

Runtime certificate, credential and other `_file`/`_dir` references also require
absolute paths. Selection and every subsequent command validate portability; an
invalid or missing selected configuration fails rather than falling back to the
current shell directory's data. The ontology path already resolves relative to
its configuration file.
