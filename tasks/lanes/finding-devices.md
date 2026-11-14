# Side task — finding devices on the plant network, safely
Status: BRIEF

Branch: `main-work/finding-devices`, made from origin/main. WANT 2a3a3e, whole item. Main-line
work in a side window: shared crates may be edited, only those named under "May edit". The
reviewer re-checks everything on the laptop before it merges.

## Brief
Goal: Kyubi can say which devices exist on a plant network without ever putting that network
at risk, and everything it finds is a proposal a person connects, never a connection.
Today Kyubi lists the points inside a device once it is given the address; it cannot find the
device. A plant network holds old and fragile controllers: one careless scan can stop a line.

Read first: WANT.md 2a3a3e, 2a3a3c and "Never break"; rules.md 8 to 13; how a reader package
declares its capabilities and its setup as data (`crates/template-source`,
`connectors/template-source`); tasks/lanes/finding-files.md (a sister task: do not build the
file walker here, take addresses from what it and names-from-files already produce).

Three ways of finding, in this order, each one off until a person turns it on:
1. No traffic. Addresses from files the site already has: an asset list, a switch or DHCP
   export, the PLC project files already read as names. Nothing is sent on the network.
2. Listening only. Announcements devices already send. Kyubi receives; it never answers.
3. Asking. Only on a range and at a pace a person approved and signed; one gentle read-only
   question per address; never a port sweep; every question logged as a sealed record; stopped
   at once by one command. A "never ask" list of addresses and ranges is always obeyed, and a
   range that overlaps it is refused with the overlap named.

Change:
1. Contract. How to listen and how to ask are capabilities a reader package declares, as
   data plus one small trait in its own file beside the existing source contract (task 023
   is changing that contract at the same time: add a separate file, do not edit the Read
   path). The engine knows no protocol; a package without the capability finds nothing.
2. What is found is a proposal: address, what answered or was heard, which installed reader
   fits and why, how it was found (file, heard, asked), and the confirmed device it most
   resembles, with the reason. Seen twice is one proposal; a device that stops answering is
   flagged, never removed.
3. Approval. The range, the pace and the never-ask list are a signed site setting with who
   and when; without one, way 3 cannot start. Pace and limits are policy data, none in Rust.
4. Nothing connects. Turning a proposal into a source is the existing setup path and a
   person's action.
5. CLI only: show what was found and how; approve a range; stop asking; edit the never-ask
   list. Plain words.
6. Proof: a simulated network in the smoke run (loopback devices from `template-source`,
   one of them on the never-ask list, one that answers slowly, one that is only in a file).

May edit: `kyubi-core` (a new file for the capability and the proposal type only),
`kyubi-source-process`, `template-source` and its connector, `kyubi-bin` (commands and
composition), `kyubi-config` (the signed setting). No vendor or protocol name in a shared
crate; the adapter-agnostic guard passes.

Don't: scan ports; ask an address outside the approved range or on the never-ask list; ask
faster than the approved pace under any error path; connect to anything; build a screen;
touch WANT.md; change the Read path of the source contract.

Check:
- format, clippy -D warnings, tests of every touched crate; the guard passes.
- Tests that fail if the safety rules break: no question leaves before an approved range
  exists; none goes to a never-ask address; the count of questions over a run never exceeds
  the pace; "stop" ends asking within one interval; every question has its sealed record.
- A reader copied from `template-source` under a new name gains finding with no shared edit.
- Tutorial `docs/tutorials/finding-devices.md` (rules.md 12): find one device from a file,
  hear one, approve a small range and find a third, see the never-ask device skipped, stop.
- Say in Result exactly which checks could not run in this window and why. Do not weaken a
  guard to get a pass.

## Result

## Review
