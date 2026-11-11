"""Preview an openMAINT source or deliver one read-only traversal."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
from .plugin import Profile, ADAPTERS
from kyubi_connector.ingress import IngressClient
from kyubi_connector.outbox import Outbox
from kyubi_connector.runtime import poll_pages, poll_to_outbox


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", type=Path, required=True)
    parser.add_argument("--expect-profile-digest", help="Require the reviewed canonical profile digest")
    parser.add_argument("--preview", action="store_true", help="Read one page and report its summary")
    parser.add_argument("--outbox", type=Path)
    parser.add_argument("--ingress")
    parser.add_argument("--ingress-token-reference", default="env:KYUBI_BUSINESS_TOKEN")
    parser.add_argument("--allow-loopback-http", action="store_true", help="Allow HTTP for a local demo")
    args = parser.parse_args(argv)
    if args.preview and (args.outbox is not None or args.ingress is not None):
        parser.error("--preview cannot be combined with --outbox or --ingress")
    if not args.preview and (args.outbox is None or args.ingress is None):
        parser.error("delivery requires --outbox and --ingress")
    profile = Profile.load(args.profile.read_bytes())
    if args.expect_profile_digest is not None and args.expect_profile_digest != profile.digest:
        parser.error("openMAINT profile changed after review")
    plugin = ADAPTERS[profile.connection.plugin](profile)
    if args.preview:
        reader = profile.reader(allow_loopback_http=args.allow_loopback_http)
        with closing(poll_pages(plugin, reader)) as pages:
            page = next(pages)
        print(json.dumps({
            "scope": profile.connection.scope,
            "instance": profile.connection.instance,
            "resource": profile.class_name,
            "profile_digest": profile.digest,
            "page_records": len(page.entities),
            "has_more": page.next_token is not None,
        }))
        return
    if not args.ingress_token_reference.startswith("env:"):
        raise SystemExit("Unsupported standalone ingress credential reference")
    token = os.environ.get(args.ingress_token_reference[4:])
    sender = IngressClient(args.ingress, token=token)
    reader = profile.reader(allow_loopback_http=args.allow_loopback_http)
    try:
        with Outbox(args.outbox, scope=profile.connection.scope, instance=profile.connection.instance) as outbox:
            poll_to_outbox(plugin, reader, outbox, sender, plugin.encode)
    finally:
        reader.close()
    print("Traversal delivered and checkpointed. This is snapshot collection, not complete change history.")


if __name__ == "__main__":
    main()
