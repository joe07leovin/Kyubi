# Lane: adapter-spawn-diag

Branch `main-work/adapter-spawn-diag` from `origin/main`. Asked by the review queue: an adapter
started by the Windows service (`NT SERVICE\kyubi`, exes under
`C:\ProgramData\Kyubi\data\adapter-packages\objects\<hash>\`) stops before connecting and
nothing says why.

## What the spawn path does (read, not run on Windows)

One factory (`kyubi_base::package_factory`) starts every source package, for collection and
for the front door's test and browse. `kyubi_process::ManagedChild` launches it:

| Part | What happens | Under the service |
|---|---|---|
| Working folder | not set: inherited | the service's, normally `C:\Windows\System32` |
| Environment | cleared; given TMP/TEMP/TMPDIR (package temporary folder), the adapter ids, data folder, security policy, data files; `SystemRoot` added on Windows | no PATH, USERPROFILE, APPDATA, ProgramData, COMPUTERNAME |
| Paths given | `canonicalize()`d | on Windows these are `\\?\C:\...` spellings |
| Secrets | references resolved by the host, sent in the Open request, never in env | fine |
| CA file | `native-mqtt-in` reads `ca_file` as given; a relative path is taken from the working folder (kyubi-mqtt refuses relative, native-mqtt-in does not) | relative CA = System32, and the service account must be able to read the file |
| Error output | **discarded** (`Stdio::null`) | the only place a package can say why it stopped |
| Front door test | a failure the source retries (process crashed) was **dropped**; the deadline message listed unread channels only | the person sees a timeout, no cause |

## Fixed here (with tests)

1. The source host keeps the last bytes of the package's error output (`stopped.toml`:
   `kept_output_bytes = 2048`, `exit_wait_ms = 250`) and, when the pipe closes, the error says
   how it stopped and why: `source process connection closed; the package stopped with exit
   code 7 (0x7); its error output: ...`, credentials blanked. New `Error::Stopped`, handled as
   a crash like `Io`. Test `a_package_that_stops_before_answering_says_how_and_why`.
   Windows exit codes now show in hex: `0xc0000135` = a DLL was not found,
   `0xc0000022` = access denied (service account cannot read/execute the object folder).
2. The front door's source test keeps the last retried failure and adds it to the deadline
   message (`; last source failure: source process crashed: ...`). Test
   `a_stopped_package_keeps_how_and_why_in_the_test_message`.

## Not changed; for the owner's laptop (check in this order)

1. Run the test again: the message now carries the exit code and the package's own words.
2. `icacls C:\ProgramData\Kyubi\data\adapter-packages\objects\<hash>` must give
   `NT SERVICE\kyubi` read and execute; the same for the CA file and its folder.
3. Give `ca_file` as an absolute path. Recommendation: native-mqtt-in refuses a relative
   `ca_file` the way kyubi-mqtt does (needs a test PEM fixture; not done here).
4. If the exit code is `0xc0000135`, the package needs a runtime DLL not on the system path:
   the cleared environment has no PATH.
5. If a package mishandles `\\?\` paths in TMP or its data folder, strip the prefix in
   `installed_sources::environment` (dunce-style), Windows only.

## Result

| | |
|---|---|
| Tests | kyubi-source-process all pass (39 session); kyubi-base failure_text 1 |
| Decision | Error output is now kept by default for source packages, as sinks already allow; credential values are blanked before it is shown |
