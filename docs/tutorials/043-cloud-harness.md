# Nexo and two plants in AWS, tested end to end in one command

A fire drill in a real building. You bring in the people, close a corridor and see that
everyone still gets out, swap the alarm panel for a newer one and back again, and when it is
over the building is left as it was. The cloud harness does that with Kyubi: it rents three
machines in AWS, puts Nexo on Kubernetes and two plant boxes beside it, checks that the plants'
records reach Nexo and verify, cuts the link and kills Nexo, updates Nexo and rolls it back,
and then gives every machine back.

Nothing here has been run against AWS yet: the owner gives the keys first.

## What you need

- Linux (the boxes run the programs you built), Python 3.11+, `terraform` 1.9+, `helm` 3.16+,
  `openssl`, `ssh`, `scp`, `ssh-keygen`.
- The release build's outputs: Nexo's image (`kyubi-central-linux-x64.oci.tar`), the boxes'
  package (`kyubi_<version>_amd64.deb`) and the built `template-source` and `sealed-link`
  programs (`cargo build --release -p template-source -p sealed-link`).
- AWS keys in the environment (`AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, or
  `AWS_PROFILE`) and your own public address.

## 1. Look before you rent

```text
python3 tools/cloud/harness.py plan
```

Expect:

```text
plan: the layout validates and passes its tests; the chart lints and renders Nexo
plan: run would do: up, central, sites, cross-site, outage, update, rollback, teardown
```

`plan` touches no cloud. It checks the Terraform layout (`deploy/cloud/aws`) with its own
tests against a mocked AWS: every machine ends itself after `lifetime_minutes`, disks are
encrypted, Nexo admits only the two plants and you, a plant admits only your SSH, and an
operator range of the whole internet is refused. It also renders the Helm chart for Nexo.

## 2. Run it

```text
python3 tools/cloud/harness.py run --operator-cidr 203.0.113.7/32 \
  --central-image dist/kyubi-central-linux-x64.oci.tar --image-name localhost/kyubi-central:latest \
  --site-package dist/kyubi_0.1.0_amd64.deb --packages target/release
```

Each step prints `== <step>` and `== <step>: ok`:

| Step | What you should see happen |
| --- | --- |
| up | three machines in a new network, tagged `kyubi-harness=<run id>` |
| central | k3s ready; Nexo installed with the chart (`role: nexo`), its keys as Kubernetes Secrets |
| sites | each plant installs the package, starts a simulated source, is enrolled and approved, starts its link |
| cross-site | Nexo lists both sites, their records grow, and each copy verifies |
| outage | site-a is cut off from Nexo for a minute and keeps collecting, then catches up; the Nexo pod is deleted and comes back on its volume |
| update | Nexo moves to the second image tag; copies still verify; both sites resume |
| rollback | Nexo goes back; the same checks |
| teardown | everything destroyed: `== teardown: ok, nothing left` |

The last line is `PASS: Nexo and both sites end to end, torn down`.

## When something goes wrong

- `run: no AWS credentials …; nothing was started`: set the keys; nothing was rented.
- `== <step>: FAILED: …`: the reason follows. The machines are still torn down; the evidence
  folder (`target/cloud-harness/run-…`) keeps the Terraform state, the run's certificates and
  the settings used.
- `--keep` leaves the machines for you to look at. They still end themselves after
  `lifetime_minutes` (tools/cloud/harness.toml), and `terraform destroy` in the evidence
  folder's `terraform` folder removes them sooner.
- `== teardown: FAILED`: delete what is tagged `kyubi-harness=<run id>` in the AWS console.

Every type, version, size and wait is in `tools/cloud/harness.toml`.
