# Check what a change can break

The gate is like a circuit directory: changing a supply checks its consumers, not an unrelated
room. Crate dependencies supply the Rust directory; `.github/affected.toml` assigns external
settings, packs, deployment templates and tools to their consumers and focused checks.

## Try it on the build machine

In the checkout, preview an existing runtime setting without building:

```text
python tools/affected.py --list --path config/documents.toml
```

Expect the document reader and its dependents under `affected:`, plus `affected` under
`external checks:`. Preview the installer and chart together:

```text
python tools/affected.py --list --path tools/package_install.py --path packaging/helm/templates/statefulset.yaml
```

Expect `package` and `cloud` among the external checks. Documentation stays small:

```text
python tools/affected.py --list --path docs/tutorials/selected-checks.md
```

Expect `affected: none`, `external checks: affected`, and `web checks: no`. The always-on
selection tests check that this directory still works. Preview does call Cargo metadata;
it neither compiles nor executes the selected commands.

## Packs, fixtures and proof captures

Preview a nested generator template:

```text
python tools/affected.py --list --path generate/packs/perspective-process-overview/overview.json
```

Expect both generator consumers and their dependents under `affected:`. Nested files inherit
reviewed folder ownership, including shared fixtures under `fixtures/` and `testdata/`.
Captured lane evidence stays documentation:

```text
python tools/affected.py --list --path tasks/lanes/example-proof/nested/capture.png
```

Expect `affected: none`, `external checks: affected`, and `web checks: no`. This preview
creates no file. A source that literally includes proof data still keeps its reader checks.
The selection suite also compares main's tracked top-level folders with declared or structural
owners, so a new data home needs an owner rather than silently losing its checks.

## When an input has no owner

```text
python tools/affected.py --list --path config/new-input.toml
```

Expect `AFFECTED RUN REFUSED: unclassified inputs` and exit 2. This preview creates no file.
Add an owner/check rule with a reason when adding a real input. Rules accumulate; existing
Rust reverse dependencies still expand transitively. Literal external Rust includes also
select their reader, even when a file would otherwise be documentation. Unknown executable
files under docs are refused; a new workflow needs a reviewed rule.

Run the disposable selector and real chart-renderer fixtures on the build machine:

```text
python -m unittest tools.tests.test_affected tools.tests.test_package_chart
```

Expect `OK` and `NEGATIVE CONTROL: four ownership assertions fail on actual pre-fix source`.
The control reads the frozen pre-fix selector from repository history, never copies its code
or edits a live checkout. Keep the repository history available for that proof.

A real gate is `python tools/build_setup.py -- python tools/affected.py --base origin/main`.
It always uses the actual diff; `--path` can only be used with `--list`. A failing external
check fails the whole gate. In this lane submit the branch through the coord mini queue;
never run the gate on the laptop or start it by SSH. These checks qualify selection and
local fixtures, not real cloud resources, a Kubernetes cluster or platform installers.
