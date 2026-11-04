"""Developer-only one traversal; no daemon, auto-approval or business writes."""
import argparse
import os
from pathlib import Path
from .plugin import Profile, ADAPTERS
from selvedge_connector.ingress import IngressClient
from selvedge_connector.outbox import Outbox
from selvedge_connector.runtime import poll_to_outbox


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", type=Path, required=True)
    parser.add_argument("--outbox", type=Path, required=True)
    parser.add_argument("--ingress", required=True)
    parser.add_argument("--ingress-token-env", default="SELVEDGE_BUSINESS_TOKEN")
    parser.add_argument("--allow-loopback-http", action="store_true", help="Allow HTTP for a local demo")
    args = parser.parse_args()
    profile = Profile.load(args.profile.read_bytes())
    plugin = ADAPTERS[profile.connection.plugin](profile)
    token = os.environ.get(args.ingress_token_env)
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
