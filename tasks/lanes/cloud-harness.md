# Cloud harness: Nexo and two sites on AWS, end to end, in one command
Status: BUILT 2026-11-22 offline (owner via the reviewer; R1 not landed, so this before health guard). Not run against AWS: waits for the owner's keys.

Branch: main-work/cloud-harness. Never push to main. Nothing is run against AWS until the owner
gives keys: until then every step is built and checked offline (Terraform validated against
the pinned provider, the chart rendered and linted, the harness driven by fakes).

## Brief
One command stands up Nexo on Kubernetes and two plant boxes in AWS, links them, proves the
cross-site view, survives outages, updates and rolls back Nexo, and tears everything down:

```text
python tools/cloud/harness.py plan                     # offline: validate, render, list the steps
python tools/cloud/harness.py run --operator-cidr 203.0.113.7/32   # needs AWS keys
```

| Step | What it proves |
| --- | --- |
| up | Terraform: one VPC, one public subnet, three instances (central: k3s; site-a, site-b: plain Linux), security groups, tagged with the run id |
| central | k3s ready; the Kyubi image imported; Nexo installed with the Helm chart (`role: nexo`), its keys as Kubernetes Secrets, reachable on 443 |
| sites | each box runs Kyubi as the Linux package's service with the simulated source; enrolled through Nexo's public address, approved by the human token, the link installed |
| cross-site | Nexo's sites view lists both sites; each head advances; each copy verifies (`kyubi verify` in the pod) and matches the box's own log |
| outage | (a) site-a cannot reach Nexo for a while (firewall): it keeps collecting and catches up, nothing lost or doubled; (b) the Nexo pod is deleted: Kubernetes restarts it on its volume, both sites resume |
| update | `helm upgrade` to a second image tag: the pod is replaced on the same volume; copies still verify; both sites resume |
| rollback | `helm rollback`: the same checks again |
| teardown | `terraform destroy`, always, also after a failure (`--keep` only on request); then nothing tagged with the run id is left |

## What breaks (rule 14)
| Case | Expected |
| --- | --- |
| No AWS keys, or `plan` | nothing touches AWS; `run` says which keys are missing and stops |
| A step fails | the harness says which step and why, keeps the evidence folder, and still tears down |
| The harness itself is killed | every instance terminates by itself after `lifetime_minutes` (shutdown behaviour terminate); the run id tags show what to delete |
| A site's head does not advance in time, or a copy does not verify | that step fails (never a pass on a second try) |
| Nexo's address from outside the two sites and the operator | refused by the security group |
| An inbound connection to a site | refused: a site only calls out |

## Design (decisions, the safer option)
| # | Decision |
| --- | --- |
| 1 | Three small instances, not EKS: k3s on one is real Kubernetes with Helm, starts in a minute and costs a fraction; the chart is the same one a customer uses. |
| 2 | No container registry: the harness builds the image (`tools/package_install.py image`) and imports it into k3s over SSH (`k3s ctr images import`); the second tag for update/rollback is the same build re-tagged, which exercises the upgrade and rollback path and the volume, not new code. |
| 3 | The chart gets a `role` (`edge`, the default and unchanged, or `nexo`): Nexo runs `kyubi nexo --settings`, its settings a ConfigMap, its keys Secrets (`secretRefs`), and a Service on 443 (k3s exposes a LoadBalancer Service on the node). |
| 4 | The PKI is made per run on the operator's machine (as the local rehearsal does), with Nexo's public IP in the server certificate; private keys never leave the evidence folder except as Kubernetes Secrets and the boxes' environment. |
| 5 | Every limit, wait, size, version and type is in `tools/cloud/harness.toml` (rule 13): region default, instance types, k3s version, lifetime, outage length, waits. |
| 6 | Terraform state is local to the run's evidence folder: one run, one state, destroyed at the end. |
| 7 | The operator's address is required (`--operator-cidr`), never 0.0.0.0/0; Nexo's 443 is open to the two sites' addresses and the operator only. |
| 9 | The provider is pinned exactly in `versions.tf`; no lock file is committed (one written here would hold only this machine's checksums and fail on the operator's Mac or Windows). |
| 10 | The harness takes the release build's outputs (Nexo's OCI image, the boxes' .deb, the built template-source and sealed-link programs) instead of building: the same artifacts a customer gets. The operator runs it from Linux (the package programs are copied to the Ubuntu boxes as built). |
| 11 | Helm runs on Nexo's node, driven over SSH: the Kubernetes API port is never opened to anyone. The node gets the operator's own helm binary (Linux, checked by `plan`), copied over SSH: no download on the node, nothing unpinned. |
| 12 | A box runs Kyubi from the .deb's program under its own transient unit with the harness's settings (the package's service is disabled), and the link key reaches it through a 600 file, never a command line; the source and link packages are installed with the smoke tools' own `install`, over SSH. |
| 8 | Remote steps go through one small transport (SSH with a per-run key that Terraform registers); tests drive the same steps through a fake transport and a fake Terraform. |

## Build (one push each)
| Step | What |
| --- | --- |
| 1 | Chart `role: nexo`: Service, ConfigMap, args; rendered and linted for both roles in a test |
| 2 | `deploy/cloud/aws` Terraform: network, groups, instances, key, lifetime guard, outputs; `fmt` and `validate` in a test against the pinned provider |
| 3 | `tools/cloud/harness.py` + `harness.toml`: plan, run, steps above, teardown on failure; tests with fakes |
| 4 | Tutorial, Result, proof |

## Result
| Piece | Proof | Commit |
| --- | --- | --- |
| Chart `role: nexo`: `kyubi nexo --settings`, public files beside the settings, Service on 443 → container 8443 (unprivileged), TCP probe; edge unchanged with no Service; schema refuses an unknown role, nexo without settings, a privileged port, a file name with a path | helm 3.16.4 here: lint --strict, both roles rendered, 8 forbidden values refused; the same checks added to `packaging/tests/container_check.py` (helm step, laptop) | step 1 |
| `deploy/cloud/aws`: VPC, public subnet, central (k3s pinned by version) and sites (fixed EIPs), groups (Nexo: link from the sites' /32 and the operator; sites: SSH from the operator only), per-run key, encrypted gp3, IMDSv2, each instance ends itself after `lifetime_minutes`, run-id tags | terraform 1.9.8 + aws 5.80.0 here (mirror from releases.hashicorp.com): fmt, validate, `terraform test` with a mocked provider 4/4 (lifetime and encryption, groups, 0.0.0.0/0 refused, unbounded lifetime refused); a mutation (stop instead of terminate) fails it | step 2 |
| `tools/cloud/harness.py` + `harness.toml`: `plan` (tools, inputs, `terraform fmt/validate/test`, chart lint and Nexo render) and `run` (up, central, sites, cross-site, outage: link firewalled then Nexo pod deleted, update, rollback; teardown always, leftovers fail the run); refuses to start without AWS keys or with a wide operator range | `tools/tests/test_cloud_harness.py` 10 ok (keys, range, settings sections, order, failure named + teardown, --keep, leftovers, waits, head advance, Terraform folder, PKI SAN, no private key in Nexo's values); `plan` run here: ok; `checks.py tests tools-local` 89 ok | step 3 |
| Tutorial `043-cloud-harness.md`; helm on Nexo's node is the operator's own binary (no download); proof `affected.py --base origin/main`: fmt, architecture ok (0 crates touched); `checks.py tests tools-local` 89 ok; `plan` ok here | `affected.py` log | step 4 |

## Not covered (until the first run with the owner's keys)
- Nothing has run in AWS: the remote commands (k3s, helm on the node, the boxes' installs over
  SSH, iptables, pod replacement) are written but only their order, guards and checks are
  tested here. The first run is the test of them; expect fixes from it.
- The copy is checked by `kyubi verify` and by heads that keep moving, not yet byte for byte
  against each box's log (the local rehearsal's `copy_witness` does that; it is not in the image).
- One region, x86_64 only; no EKS (decision 1); no cost report (the lifetime guard bounds it).
