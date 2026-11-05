# openMAINT adapter preparation

Status: card reads have fixture coverage. Workflow reads were verified against
the local openMAINT 2.4.2 / CMDBuild 4.2.0 demo using REST v3. Two traversals of
the three CorrectiveMaint instances produced three unique, verified WAL records.

## Explicit API contract

This candidate targets the documented **CMDBuild 4.0 REST v3 contract**,
not every openMAINT release. Technical references:

- [Official 4.0 Webservice Manual](https://www.cmdbuild.org/file/manuali/versione-4.0/cmdbuild_webservicemanual_eng_v40.pdf), cards section 4.2.21 and session/header examples.
- [Official newer API announcement](https://www.openmaint.org/en/resources/news/cmdbuild-4-2-release-now-available-2013-27-march-2026): API v4 also exists; never silently treat it as v3.

The adapter reads `classes/{class}/cards` using a provisioned session in the
`CMDBuild-Authorization` header. Session provisioning and renewal are external to this adapter. An expired session fails visibly, without an
authentication retry loop. Verify actual server/API compatibility before using it.
The reference is a protocol baseline, not a recommendation to deploy an old version.

## Boundaries

This independently installable vendor package depends on the shared connector
SDK, never another vendor. The compatibility runner still uses its existing
Python HTTP, outbox and checkpoint services. Its launch commands and state remain
unchanged during migration to the Rust host.

The new `python -I -m kyubi_openmaint.host` entry point is a pure read plugin for
an interpreter where the approved package and SDK are installed. It implements
the [Rust process contract](../../docs/plugin-process.md): vendor read planning,
response interpretation and the unchanged entity/submission encoder. It does not
open HTTP, resolve a session value, poll, open an outbox, deliver data or own a WAL.
Rust owns process supervision and result validation; native HTTP/delivery and
checkpoint migration remain pending before the TUI switches to this path.

Both runners share `plan_read`, `decode_page` and `encode`. Compatibility fixtures
were frozen from the previous runner before extraction, including its profile
digest, request path, Unicode/floating payload bytes and next-page token. Python
tests and the real Rust-to-Python host test preserve those exact submissions.

Select one concrete class per profile/instance/outbox. `DemoAsset` in
`examples/profile.json` is a placeholder, **not a standard openMAINT class**.
A real installation determines its class names, fields and workflows. We do not
assume an asset class or work-order status field, nor treat workflow instances
as cards. Class identifiers are currently limited to ASCII letters/digits/_ with
a letter/_ first, maximum 128 characters. Unsupported classes need explicit work.

The plugin validates success/data, card identity/type, page size and duplicate
IDs within a page. It uses bounded offset snapshots. A valid server count ends traversal when
reached; without one, an actual empty page is required. Short pages alone do not
prove completion because servers may impose smaller limits. Invalid counts or
no progress fail visibly. Continuations bind the selected class and page size. Server-side ordering,
concurrent page movement, intermediate updates and absent/deleted objects are
not inferred or guaranteed. No native revision/history support is claimed.

Every returned card field, including its original status/metadata, is preserved
in deterministic UTF-8 JSON (sorted keys, compact separators). These submitted
entity bytes are not the original HTTP page bytes. Payload hashing is explicitly
the revision strategy; even permission/display metadata changes may create a new
snapshot. No automatic ontology edits or equipment linking occurs.

## Developer checks

From the repository root on macOS/Linux:

```sh
PYTHONPATH=connectors/python:connectors/python-openmaint python3 -m unittest discover -s connectors/python-openmaint/tests -v
```

On Windows PowerShell, set the same two paths in `PYTHONPATH` using `;`, or install
the SDK and this plugin in a dedicated environment. Fixture tests exercise real
loopback HTTP but synthetic responses/receipts. WAL durability is established
separately by the [shared ingress tests/rehearsal](../../docs/business-durable-ingress.md).

## Real-instance handover checklist

Before claiming a live integration, record the openMAINT and CMDBuild versions,
actual API contract/base URL, concrete resource class and read-only permissions.
Verify authenticated reads and actual pagination/schema against that endpoint.
If the work order is a workflow instance, implement its documented resource path
rather than changing this card reader to guess it. Confirm source ordering and
change-history/deletion capabilities independently.

Use separate environment secret references for the provisioned vendor session
and local ingress token. Do not paste credentials into profiles, docs or chat.
Select a stable dataset scope and a unique connector instance; use the same pair
in the [explicit ingress allowlist](../../docs/business-durable-ingress.md).
Changing page size while a page is pending requires completing/recovering it with
the old profile first; never delete pending recovery state to bypass a mismatch.

To test a profile before enabling delivery, run the connector with
`--profile /absolute/path/openmaint.json --preview`. It reads one page and
prints the dataset, resource, record count and whether more pages are
available. The preview requires the vendor session reference only.

In Configure, **Shift+B** runs the same preview using a
`business-preview.toml` beside the workspace's `channels.toml`:

```toml
python = "/absolute/path/to/python"
profile = "/absolute/path/to/openmaint.json"
timeout_ms = 10000
max_response_bytes = 4096
```

Use an interpreter with both Kyubi connector packages installed. On Windows,
use absolute Windows paths in TOML literal strings. Provision the session in
the environment named by the profile before starting the TUI. For an explicit
local HTTP fixture, set `allow_loopback_http = true` in the preview settings.

For one reviewed snapshot traversal, add a delivery section to the same file:

```toml
[delivery]
outbox = "/absolute/path/to/openmaint-outbox.db"
ingress = "127.0.0.1:18840"
ingress_token_env = "KYUBI_BUSINESS_TOKEN"
timeout_ms = 60000
```

With Kyubi business ingress running and the source allowlisted, press
**Shift+B** to preview, **d** to review the destination, and **y** to deliver.
If the traversal does not report completion, reconcile the existing outbox
and WAL before retrying.

The developer-only one-traversal entry point is:

```sh
PYTHONPATH=connectors/python:connectors/python-openmaint python3 -m kyubi_openmaint \
  --profile /absolute/path/openmaint.json \
  --outbox /absolute/path/openmaint-outbox.db \
  --ingress http://127.0.0.1:18840
```

It assumes `kyubi run` already has business ingress enabled, valid session/
ingress secrets are available, the profile has been adapted to a verified server,
and HTTPS is configured. It does not install or activate a background worker.
Recurring scheduling and profile editing in the TUI remain forthcoming work.
An orchestrator can pass `--expect-profile-digest` to require the exact
canonical profile it reviewed. A mismatch fails before opening the outbox or
contacting either endpoint.

Acceptance on the real instance: observe one approved asset, observe its related
work order through its actual resource API, change it using the vendor UI, and
verify distinct immutable WAL records and safe duplicate retries. Reviewed links,
business Kokonoe projection and outbound actions follow as separate milestones.


For workflows, set `connection.plugin` to `openmaint_v3_process_instances`,
and set `class_name` and the single `connection.resources` entry to the process
name, such as `CorrectiveMaint`. This selects the workflow instances endpoint
and a separate identity and checkpoint namespace. Workflow reads request ID
ordering because unordered offset paging repeated an instance in the live demo.
Concurrent changes can still shift offsets. On the local HTTP demo, pass
`--allow-loopback-http` and use its numeric loopback URL.
