# Approving a write with your own security key

Think of a safe-deposit box that opens only with two things: the bank checks who you are at the
counter, and then you turn your own key. Nobody at the bank has a copy of your key. Kyubi's
writes work the same way: signing in says who you are, and a hardware security key (USB or NFC,
with its own PIN) proves that you, and nobody else, asked for or approved this exact write. The
key signs a fingerprint (a digest) of exactly what the screen shows; the write gateway checks
that signature against the list of people and keys the admins signed, and only then writes.

A security key cannot show what it signs. The screen shows the facts (what, which point, the
value and its unit, who asked, until when) and, beside them, the digest the key signs. The
gateway records the same digest with the write, so the two can always be compared.

Only simulators are used here. Nothing writes to a plant device.

## Try it: the whole walk in the browser, against the simulator

From the repository root (Python 3, Node and the web app's packages installed):

```
cd web && npm ci && npm run build && cd ..
python3 tools/first-slice/check_web.py --spec cypress/e2e/security-keys.cy.ts
```

Expect, at the end:

```
  signed approvals by IP address
    ✓ refuses to sign when Kyubi is opened by an IP address, and says which name to open
  signed approvals with a security key
    ✓ registers the first admin, signs the first version, clears the stop, and signs an approval

  2 passing
```

What it walks, as a person would: Settings, Security keys, type the site's recovery key and
**Enrol as the first admin**; the page shows *Register a new security key for local-operator*
and one touch registers the key. The registration waits as a change; tick *I checked: this
fingerprint is the key I just registered* and **Sign this change**: the page shows *Sign version
1 of who may approve writes*, one touch, and the site has its first admin. The first start of
the write gateway stopped every write; **Clear the kill switch** and sign. On Site, Writes,
**Approve and write** shows what your key signs (*Approve this write and send it*, the point,
*45 %*, *consumer-a*, valid until, the digest); sign, and the write is *read back and
confirmed*. An approval sent without a signature is refused (*This step needs your security
key*), and the same page opened by its IP address says *Open Kyubi by its site name to sign:
https://localhost*. (The browser's key in this check is a stand-in that answers exactly what the
page asks; the signature checks are tested below with software keys that sign like a real key.)

## Try it: the checks the front door and gateway make

```
cargo test -p kyubi-role-screen --lib -- writes site_name
```

Expect `test result: ok. 10 passed`. Among them: a request and an approval leave the inbox with
a signature over exactly the facts the gateway seals; another person's key, no signature, a
stranger's policy, or a stale view are refused; a new key waits until an admin signs; the first
admin enrols only with the site's recovery key and a key with a PIN (a synced passkey is
refused); the kill switch is cleared only by an admin's signature over the stop in force; an IP
address is never a site name.

## Try it: give a box its site name

Security keys sign only for a name over https, never for an IP address. On a box prepared as in
the install tutorial (`try-box`, after its browser set-up), name it:

```
cargo build -p kyubi-bin
target/debug/kyubi --config try-box/kyubi.toml first-run site-name 192.168.1.20
```

Expect it refused:

```
kyubi: 192.168.1.20 is an IP address: security keys sign only for a site's host name; set the site's host name and open the front door by that name
```

Then with a name (here `localhost`, which reaches this computer without any DNS):

```
target/debug/kyubi --config try-box/kyubi.toml first-run site-name localhost
```

Expect (your fingerprint differs):

```
Site name: localhost
Open Kyubi at: https://localhost:9470/
Site authority (new): try-box/state/site-authority/authority.pem
Its fingerprint (SHA-256): E9:E9:BE:92:...:19:8E:10:25
It issues for localhost only, and its key was not kept: running this again makes a new one.

Restart Kyubi, then on each computer that opens it:
  1. Make localhost reach this computer (the site's DNS, or a line in the hosts file).
  2. Remove an earlier "Kyubi site authority" it trusts, if any, then trust this one,
     comparing the fingerprint:
     Windows:  certutil -addstore -f Root "try-box/state/site-authority/authority.pem"
     macOS:    sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain "try-box/state/site-authority/authority.pem"
     Linux:    sudo cp "try-box/state/site-authority/authority.pem" /usr/local/share/ca-certificates/kyubi-site.crt && sudo update-ca-certificates
  3. Open https://localhost:9470/ by its name (never by an IP address: security keys sign only for the name).
```

The authority can issue for the site's name only (a browser refuses anything it signs for
another name), and its private key is dropped as soon as the front door's certificate is made:
nothing on this computer can issue another certificate under it. Running the command again
renews the certificate with a new authority (another fingerprint): on each computer, remove the
old *Kyubi site authority* and trust the new one.
(Kyubi's start line still says `Web front door: http://...`; the door answers on https only.)
Nothing reaches the internet. With a real key: restart Kyubi, trust the authority, open the
https address, and enrol under Settings, Security keys as above, touching your key when asked.

## What you see when it goes wrong

- *Open Kyubi by its site name to sign: https://...*: the page was opened by an IP address or
  another name. Open it by the site name.
- *The key did not sign: it was not touched in time, its PIN was not given, or signing was
  cancelled.*: touch the key and type its PIN; nothing was sent.
- *That security key was not taken: use a hardware security key with a PIN, not a passkey kept
  in a phone or a password manager.*: synced passkeys and keys without a PIN are refused.
- *That recovery key does not open this site*: type the recovery key set-up gave you.
- *A change to who may approve already waits for admins' signatures*: sign or discard it first.
- *Approvals need the screens' inbox*: the gateway takes commands only over a broker, which can
  ask but never approve; name the gateway's inbox folder (`write_inbox`) in the screens settings.
- *The kill switch stops every write*: an admin clears it with their key (and the kill-switch
  file beside the gateway says `off`).
- A red band on every screen, *A recovery replaced the admins*: an admin acknowledges it with
  their key under Settings, Security keys; until then no write is sent.
