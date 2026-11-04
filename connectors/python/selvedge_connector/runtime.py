"""Shared bounded poll traversal; vendor plugins own page semantics.

Page traversal is separate from delivery. The optional durable path coordinates
the shared outbox and authenticated ingress; vendor plugins never touch the WAL.
"""
from dataclasses import dataclass
from typing import Protocol
from .http import ConnectorError


@dataclass(frozen=True)
class Page:
    """Bounded vendor page and opaque next continuation token."""
    entities: tuple
    next_token: str | None

    def __post_init__(self):
        if len(self.entities) > 500:
            raise ConnectorError("plugin page exceeds 500 entities")
        if self.next_token is not None and (not isinstance(self.next_token, str)
                                            or not 1 <= len(self.next_token.encode()) <= 8192):
            raise ConnectorError("invalid continuation token")


class Plugin(Protocol):
    """Vendor boundary: shared reader injected, pagination/schema kept local."""
    def read_page(self, reader, token: str | None) -> Page:
        """Return a bounded page or a redacted schema/capability failure."""
        ...


def poll_pages(plugin: Plugin, reader, *, max_pages=100, start_token=None):
    """Yield at most max_pages, one page at a time, no whole-dataset buffering.

    Repeated tokens fail visibly. A healthy empty terminal page is allowed.
    Exceeding the traversal budget fails; it never silently reports completion.
    """
    if type(max_pages) is not int or not 1 <= max_pages <= 1000:
        raise ValueError("invalid page limit")
    if start_token is not None and (not isinstance(start_token,str) or not 1 <= len(start_token.encode()) <= 8192):
        raise ValueError("invalid initial cursor")
    token = start_token
    seen = {token} if token is not None else set()
    try:
        for _ in range(max_pages):
            reader.check_cancelled()
            page = plugin.read_page(reader, token)
            if not isinstance(page, Page):
                raise ConnectorError("plugin returned invalid page")
            if page.next_token is not None and page.next_token in seen:
                raise ConnectorError("pagination token repeated")
            yield page
            if page.next_token is None:
                return
            seen.add(page.next_token)
            token = page.next_token
        raise ConnectorError("page traversal budget exhausted")
    finally:
        reader.close()


def poll_to_outbox(plugin, reader, outbox, sender, encode_entity, *, max_pages=100):
    """Recover pending delivery before polling, then checkpoint complete pages.

    encode_entity belongs to the vendor plugin: shared delivery never guesses
    external IDs, source revisions, deletion semantics or entity schemas.
    No scheduling/automatic activation is implied by this one-traversal helper.
    """
    outbox.deliver(sender, check_cancelled=reader.check_cancelled)
    pages = poll_pages(plugin, reader, max_pages=max_pages, start_token=outbox.checkpoint)
    try:
        for page in pages:
            outbox.stage((encode_entity(entity) for entity in page.entities),
                         expected_checkpoint=outbox.checkpoint, next_token=page.next_token)
            outbox.deliver(sender, check_cancelled=reader.check_cancelled)
    finally:
        pages.close()
