# A green check means work ran

A checklist is like a roll call: a renamed or absent person cannot answer for the
one you expected. The checked runner lists tests, matches their actual outcomes,
and reports ignored tests with their reasons. Its selections and expectations are
reviewed data in `.github/checks.toml`.

Try the small child-process simulator from the repository root (Python 3.11+ and
the pinned Rust toolchain must be installed):

```sh
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
python3 tools/checks.py tests simulator
```

After the build and four named results, expect:
`CHECKED: 4 tests run; 0 ignored with reason; 0 failed`.
The simulated source exchanges credentials over its private child channel; it
connects to no machine. Now prove that a missing need is a failure:

```sh
unset KYUBI_TEST_PLUGIN_PYTHON
python3 tools/checks.py tests simulator
```

Expect a nonzero exit, four failed tests and a cause beginning
`set KYUBI_TEST_PLUGIN_PYTHON`. Restore the setting before another run.

```sh
export KYUBI_TEST_PLUGIN_PYTHON="$(command -v python3)"
python3 tools/checks.py tests fixtures
python3 -m unittest tools.tests.test_checks
```

The fixture run reports 34 tests run and two ignored child entrypoints, each naming
the parent that exercises it. The accounting regressions pass and demonstrate that
a renamed, deleted, unexecuted or unexpectedly ignored required test fails the check.
`tests docker` explicitly runs the ignored container fixtures and needs Docker;
`tests rehearsals` needs the explicit preview and broker rehearsal settings.
A full local run also needs a supported local filesystem for sealed-log recovery;
an unsupported filesystem is an error, never a successful skip.
