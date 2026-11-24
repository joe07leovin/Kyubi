# Check what a change can break

The check runner is a delivery list: every changed input needs an owner, and an owner's
dependants travel with it. A settings file can change the program just as a Rust file can.

From a checkout with the pinned Rust toolchain and the build prerequisites installed:

```powershell
python tools/affected.py --list --base origin/main
```

It prints the number and names of affected crates and the additional named checks. Review
the ownership data in `.github/affected.toml`: document settings select documents and screen
consumers; screen settings select screen consumers; installer and chart inputs select their
packaging or Helm checks; deployment and workflow inputs select their declared checks.
Every transitive Rust consumer is added from Cargo metadata. A documentation-only change
selects no unrelated executable suite. An unclassified behavior input refuses visibly.

Run the selected proof from the same checkout:

```powershell
python tools/build_setup.py -- python tools/affected.py --base origin/main
```

The final line must say `AFFECTED RUN PASSED`. A failed check keeps a failing exit code.
For a single already-committed change use `--base HEAD^`; before committing use `--base HEAD`.
Do not choose a base that excludes code awaiting review.

Chart checks need Helm on PATH. The native rehearsal uses the official, checksum-verified
[Helm 4.3.2 release](https://github.com/helm/helm/releases/tag/v4.3.2), under Apache-2.0;
it is a developer tool, not part of the Kyubi runtime. Run just the existing chart rehearsal:

```powershell
python packaging/tests/container_check.py --helm-only --helm-program helm
```

Expected: strict lint, both roles render, eight forbidden values refuse, then
`HELM CHECK PASSED`. It creates a disposable chart and starts no service or container.
The complete container rehearsal remains available with `--archive`; Helm-only does not
claim container, installation or cluster proof.

If an input has no owner, the runner prints `AFFECTED RUN REFUSED` naming it. Declare its
actual owner or executable check in the map, add a selection regression, and run that check.
An empty command, unknown crate, unreadable map or unavailable required tool cannot pass.
External lock changes keep the conservative Rust closure; a lock change consisting only of
existing local dependency edges selects those local owners and all their dependants.

The packaging checks also verify that runtime data folders ship through the shared lookup,
including the default learning packs, and that an SBOM's checksum matches its exact bytes
on disk. They refuse missing assets and altered release documents without starting Kyubi.
