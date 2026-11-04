"""Two incompatible synthetic API plugins. Neither represents a real vendor."""
from urllib.parse import urlencode
from selvedge_connector.http import ConnectorError
from selvedge_connector.runtime import Page


class OffsetCmms:
    def read_page(self, reader, token):
        offset = 0 if token is None else int(token)
        body = reader.get_json("work-orders?" + urlencode({"offset": offset, "limit": 2}))
        if (not isinstance(body, dict) or set(body) != {"rows", "total"}
                or not isinstance(body["rows"], list) or type(body["total"]) is not int
                or body["total"] < 0 or not all(isinstance(row, dict) and isinstance(row.get("id"), int)
                                              and isinstance(row.get("version"), int) for row in body["rows"])):
            raise ConnectorError("invalid offset CMMS page")
        rows = tuple(body["rows"])
        next_offset = offset + len(rows)
        if not rows and next_offset < body["total"]:
            raise ConnectorError("offset API made no progress")
        if len(rows) > 2 or next_offset > body["total"]:
            raise ConnectorError("invalid offset count")
        return Page(rows, str(next_offset) if next_offset < body["total"] else None)


class CursorBusiness:
    def read_page(self, reader, token):
        body = reader.get_json("purchase-orders" + ("?" + urlencode({"after": token}) if token else ""))
        if (not isinstance(body, dict) or set(body) != {"data", "next"}
                or not isinstance(body["data"], list)
                or not all(isinstance(row, dict) and isinstance(row.get("key"), str)
                           and isinstance(row.get("etag"), str) for row in body["data"])):
            raise ConnectorError("invalid cursor business page")
        return Page(tuple(body["data"]), body["next"])
