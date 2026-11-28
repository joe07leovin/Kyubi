# A database driver and a delivery transaction

A driver is a courier; a transaction is the signed receipt for the whole delivery.
Being able to send a SQL statement does not mean a driver can confirm a batch.

Adapter authors supply a raw statement/query session. If it accepts bound parameters,
it exposes a separate port that must implement both parameterized operations. The
reviewed SQL profile supplies row preparation, begin, put, commit and rollback to the
existing delivery coordinator. Every transaction implementation must explicitly
implement those five operations; rollback has no inherited no-op.

Try the selected check on a build host, from this branch:

```sh
python tools/affected.py --base origin/main
```

This runs the existing installed-destination tests against disposable database
simulators, including PostgreSQL and MySQL. Expect `installed_sink_shared_contract`,
`replay_and_lost_confirmation_keep_exact_remote_rows` and the capability tests to pass,
then `AFFECTED RUN PASSED`. No production database or device is used. A compilation
error is a failed check, not a reason to remove a required method.

The negative documentation examples omit transaction operations and rollback. They
must fail to compile; the documentation tests report success only when compilation is
refused. The same examples compiled against the old transaction interface.

A bound-value profile paired with a driver lacking parameter support is refused
before preparation or row SQL is sent. A missing SQL profile is refused during setup
validation. A put or commit error still follows the existing rollback/discard path;
a lost confirmation does not advance delivery. Parameter values remain separate from
SQL text, including hostile text. Statement-only profiles retain their reviewed
escaping and individual-acknowledgement rules; they do not gain database atomicity.

There is no new operator screen, transport, retry policy, capacity limit or service.
On the development laptop, submit the branch to the coordination queue instead of
running this build command locally.
