"""Writes the EXAMPLE fixture PDFs for crates/kyubi-documents' tests (run from the repository
root): a two-page pump datasheet and a one-page P&ID with tag labels. Text in simple fonts,
content streams Flate-compressed, as office tools write them."""
import zlib
from pathlib import Path

HERE = Path(__file__).parent


def pdf(pages):
    """pages: list of content streams (bytes). Returns a PDF with a catalogue and page tree."""
    objects = []
    def add(body):
        objects.append(body)
        return len(objects)
    font = add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
    pages_id = len(objects) + 1 + 2 * len(pages)
    kids = []
    for content in pages:
        data = zlib.compress(content)
        stream = add(b"<< /Length %d /Filter /FlateDecode >>\nstream\n" % len(data) + data + b"\nendstream")
        kids.append(add(b"<< /Type /Page /Parent %d 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 %d 0 R >> >> /Contents %d 0 R >>" % (pages_id, font, stream)))
    assert add(b"<< /Type /Pages /Kids [" + b" ".join(b"%d 0 R" % k for k in kids) + b"] /Count %d >>" % len(kids)) == pages_id
    catalog = add(b"<< /Type /Catalog /Pages %d 0 R >>" % pages_id)
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    for offset in offsets:
        out += b"%010d 00000 n \n" % offset
    out += b"trailer\n<< /Size %d /Root %d 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, catalog, xref)
    return bytes(out)


def lines(rows, x=56, top=780, step=18):
    parts = [b"BT /F1 11 Tf %d TL %d %d Td" % (step, x, top)]
    for row in rows:
        text = row.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)").encode("cp1252")
        parts.append(b"(" + text + b") Tj T*")
    parts.append(b"ET")
    return b"\n".join(parts)


datasheet = pdf([
    lines([
        "EXAMPLE pump datasheet",
        "Tag: P-101",
        "Type: Centrifugal pump, end suction",
        "Service: clear water transfer, area A1",
        "Rated flow 0 to 120 m3/h",
        "Differential head 10 to 45 m",
    ]),
    lines([
        "Motor and protection",
        "Speed 740 to 1480 rpm",
        "Bearing temperature 0 to 90 °C",
        "High temperature alarm at 80 °C",
        "Low flow alarm at 12 m3/h",
    ]),
])
pid = pdf([
    b"\n".join([
        b"0.5 w 100 600 m 300 600 l S 300 600 m 450 600 l S",
        b"BT /F1 9 Tf 1 0 0 1 90 610 Tm (T-100) Tj ET",
        b"BT /F1 9 Tf 1 0 0 1 280 610 Tm (P-101) Tj ET",
        b"BT /F1 9 Tf 1 0 0 1 430 610 Tm (V-12) Tj ET",
        b"BT /F1 9 Tf 1 0 0 1 360 630 Tm [(FT)-50(-7)] TJ ET",
        b"BT /F1 9 Tf 1 0 0 1 280 560 Tm (VSD-1) Tj ET",
        b"BT /F1 9 Tf 1 0 0 1 320 640 Tm (PT-4 to main) Tj ET",
        b"BT /F1 8 Tf 1 0 0 1 40 40 Tm (EXAMPLE P&ID 210-A pumping, area A1) Tj ET",
    ]),
])
(HERE / "p101-datasheet.pdf").write_bytes(datasheet)
(HERE / "pid-210a.pdf").write_bytes(pid)
