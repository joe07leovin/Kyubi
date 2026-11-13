# native-sap: SAP equipment, maintenance orders and order costs (read-only)

**Not proven on a real system.** This package and its loopback simulator were
built from public documentation only. No request below has been sent to a real
SAP S/4HANA system. Treat every field as unverified until someone checks it
against a real system and SAP Business Accelerator Hub.

It reads snapshots. It sends only GET requests, never a write, work order or
status change. A snapshot is not complete change history: deletions and
intermediate changes are not seen.

## What it reads

| Entity kind | Request (below the endpoint) | Identity |
|---|---|---|
| `equipment` | `sap/opu/odata/sap/API_EQUIPMENT/Equipment?$select=...` | `Equipment` |
| `maintenance-order` | `sap/opu/odata/sap/API_MAINTENANCEORDER/MaintenanceOrder?$select=...` | `MaintenanceOrder` |
| `maintenance-order-cost-item` | `sap/opu/odata/sap/API_MAINTENANCEORDER/MaintOrderActlPlndCostItm(P_GLAccountHierarchy='...')/Set?$select=...` | `__metadata/uri` |

One settings file per kind: `settings-equipment.json`, `settings-orders.json`,
`settings-costs.json`. Each names the service path (`service`), the entity set,
the record selector `/d/results` and the identity. Optional: `sap_client` (sent
as the `sap-client` query parameter); for cost items, `parameters` holds the
`P_GLAccountHierarchy` value, which must not contain `/`, `%`, `:`, `?`, `#` or
`\` (they would need percent-encoding, which the shared reader does not allow
in a path segment). A single quote is doubled.

Every request also sends `Accept: application/json`. `$format=json` is not
sent: the reachable documentation does not show it.

`$select` lists exactly the fields in the kind's mapping file, so only
documented fields are requested. Anything else the server returns is kept in
the raw record and shown as `Unmapped`.

## Paging

Only server-driven paging is implemented. When a page carries `d.__next`, its
URI names the next partial set. It is followed only when it is on the
configured origin and the same resource path; its query (for example
`$skiptoken=...`) is repeated exactly. A next link to another host, scheme or
path, or one without a query, refuses the page visibly.

Not implemented, because it could not be cited or made safe from the reachable
documentation: client paging with `$top`/`$skip` (no documented stable order,
so a record could be missed), OData V4 `@odata.nextLink` (these services are
OData V2), `$inlinecount`, `$filter`, `$expand`.

A single response is limited to 1 MiB and 500 entities (`policy.toml`). If the
server sends a larger page without `__next`, collection fails visibly; nothing
is truncated.

## Authentication

Credentials are references only. `--collect` takes optional trailing
arguments: `basic env:SAP_USER env:SAP_PASSWORD` or `bearer env:SAP_TOKEN`.
Business package manifests cannot yet declare credential requirements, so the
setup form only offers reference fields (`username`, `password`, `token`).
OAuth token fetching, X.509 client certificates and SAP-specific single sign-on
are not implemented. HTTPS uses the platform trust store; plain HTTP only for
the numeric loopback simulator.

## Version

The manifest declares the only shape implemented: `sap-odata-v2-json`
(`d/results`, `d/__next`). The server's version is not read: reported as not
announced.

## Sources

The full per-field table is `citations.json`, next to the mapping files. A test
fails if a mapped field has no citation.

SAP Business Accelerator Hub and help.sap.com could not be reached from the
build sandbox:

- https://api.sap.com/api/API_EQUIPMENT/overview (not reached)
- https://api.sap.com/api/API_MAINTENANCEORDER/overview (not reached)

What was reachable and used, all published by SAP:

- SAP's generated client for API_EQUIPMENT, version 2.1.0 (2022): service path,
  entity set, keys, property names, types, maximum lengths and labels.
  https://registry.npmjs.org/@sap/cloud-sdk-vdm-equipment-service/-/cloud-sdk-vdm-equipment-service-2.1.0.tgz
  (`Equipment.d.ts`, `Equipment.js`, `equipment-service-csn.json`)
- SAP's generated client for API_MAINTENANCEORDER, version 2.1.0 (2022): the
  same for `MaintenanceOrder`, `MaintOrderActlPlndCostItm` (key
  `P_GLAccountHierarchy`, navigation `Set`) and `MaintOrderActlPlndCostItmSet`.
  https://registry.npmjs.org/@sap/cloud-sdk-vdm-maintenance-order-service/-/cloud-sdk-vdm-maintenance-order-service-2.1.0.tgz
- SAP Cloud SDK, Apache-2.0: `$select` and other `$`-prefixed query options,
  `Accept: application/json`, `Name='value'` key predicates with doubled quotes,
  decimals as JSON strings, `__metadata` as an OData member of each entity.
  https://registry.npmjs.org/@sap-cloud-sdk/odata-common/-/odata-common-3.26.4.tgz
- SAP Cloud SDK OData V2, Apache-2.0: collections in `d.results`, dates as
  `/Date(milliseconds[+-hhmm])/`, comma-separated `$select`.
  https://registry.npmjs.org/@sap-cloud-sdk/odata-v2/-/odata-v2-3.26.4.tgz
- SAP pyodata documentation: `__next` is a URI identifying the next partial
  set; `sap-client` and `$skiptoken` as query parameters.
  https://github.com/SAP/python-pyodata/blob/master/docs/usage/querying.rst
- SAP pyodata source: `__next` sits inside `d`; a cross-origin `__next` is
  rejected. https://github.com/SAP/python-pyodata/blob/master/pyodata/v2/service.py
- RFC 3986 section 5.2 (relative next links), RFC 7617 (Basic), RFC 6750 (Bearer).

The generated clients are from 2022. Field names may have changed since, and
whether SAP has deprecated or replaced either service was not checked. The two
generated-client packages carry the SAP Developer License; they were read as
documentation only. No code from any SAP package is copied or linked here.

## Left unmapped on purpose

- Equipment: the eight `EquipmentIs...` flags are all labelled only
  "Checkbox."; `FunctionalLocation` is labelled "Object ID of Functional
  Location or Equipment." with no description (`FunctionalLocationLabelName` is
  mapped instead).
- Orders: `MaintOrdBasicStartDateTime` and the other timestamps labelled only
  "UTC Time Stamp in Short Form".
- Cost items: actual, planned, baseline and estimated amounts all carry the
  same label "Amount in Company Code Currency." (the global-currency ones too),
  so which is which is not documented. Only `AmountInCompanyCodeCurrency` is
  mapped, and whether an item is actual or planned is not documented.
- `LastChangeDateTime` is mapped, but its label is the generic "UTC Time Stamp";
  "last change" comes from SAP's property name only.

## Known limits

- Equipment has a two-part key (`Equipment`, `ValidityEndDate`; usage periods).
  The shared snapshot reader takes one identity field, so `Equipment` is used. If
  one page holds two usage periods of the same equipment with different content,
  the page is refused visibly, never merged.
- Cost items have a nine-part key, so the identity is the server's
  `__metadata/uri`. It includes the host name: reaching the same system under
  another host name gives new identities (use a new scope for it).
- The shared business suite runs against the equipment simulator. Orders and
  cost items are checked by this package's own tests (paging, exact bytes, no
  unexpected proposals); they lack the documented unit fields some suite cases
  need.

## Try it

See `docs/tutorials/adapter-native-sap.md`.
