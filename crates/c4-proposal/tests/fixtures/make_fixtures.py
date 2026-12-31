#!/usr/bin/env python3
"""Writes the synthetic proposal PDFs the tests read. Every company, customer and price here is
invented; the equipment is the kind such proposals list. Standard library only: plain PDF 1.4
with Helvetica, one content stream per page, no compression, so the files are easy to read.

    python3 make_fixtures.py   # rewrites the .pdf files next to this script
"""

import os

HERE = os.path.dirname(os.path.abspath(__file__))


def esc(s):
    return s.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")


def pdf(pages):
    """pages: a list of [(x, y, size, bold, text)], y measured up from the bottom of a Letter page."""
    objs = []

    def add(body):
        objs.append(body)
        return len(objs)

    font = add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
    bold = add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>")
    pages_id = len(objs) + 1 + 2 * len(pages)
    kids = []
    for runs in pages:
        ops = []
        for x, y, size, b, text in runs:
            ops.append("BT /%s %g Tf %g %g Td (%s) Tj ET" % ("F2" if b else "F1", size, x, y, esc(text)))
        data = "\n".join(ops).encode("cp1252")
        content = add(b"<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream")
        kids.append(add(
            b"<< /Type /Page /Parent %d 0 R /MediaBox [0 0 612 792] /Contents %d 0 R "
            b"/Resources << /Font << /F1 %d 0 R /F2 %d 0 R >> >> >>" % (pages_id, content, font, bold)))
    assert add(b"<< /Type /Pages /Kids [%s] /Count %d >>" % (b" ".join(b"%d 0 R" % k for k in kids), len(kids))) == pages_id
    catalog = add(b"<< /Type /Catalog /Pages %d 0 R >>" % pages_id)

    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for n, body in enumerate(objs, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % n + body + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
    for o in offsets:
        out += b"%010d 00000 n \n" % o
    out += b"trailer\n<< /Size %d /Root %d 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, catalog, xref)
    return bytes(out)


def table(top, cols, rows, step=14, size=9):
    """Rows of cells at the columns' x positions; None for a row is a blank line."""
    runs, y = [], top
    for row in rows:
        if row is not None:
            for x, cell in zip(cols, row):
                if cell:
                    runs.append((x, y, size, False, cell))
        y -= step
    return runs, y


def front(title, lines):
    runs = [(40, 750, 14, True, title)]
    y = 730
    for l in lines:
        runs.append((40, y, 9, False, l))
        y -= 12
    return runs


def rooms_in_column():
    cols = [40, 140, 230, 340, 500, 540]
    runs = front("Example Integration", ["Proposal #1042", "Prepared for: Sample Residence", "Date: December 1, 2026"])
    runs += [(x, 670, 9, True, h) for x, h in zip(cols, ["Room", "Manufacturer", "Model", "Description", "Qty", "Price"])]
    body, y = table(654, cols, [
        ["Living Room", "Sony", "XBR-65X900H", "65\" 4K Smart TV", "1", "$1,899.00"],
        ["", "Denon", "AVR-X3800H", "9.4 channel AV receiver", "1", "$1,699.00"],
        ["", "Apple", "A2843", "Apple TV 4K", "1", "$149.00"],
        ["", "Triad", "TS-ICS-6", "In-ceiling speakers (pair)", "2", "$598.00"],
        ["", "Control4", "C4-KD120", "Configurable keypad, 6-button", "2", "$450.00"],
        ["Kitchen", "Samsung", "QN55LS03B", "The Frame 55\" TV", "1", "$1,299.00"],
        ["", "Triad", "TS-ICS-6", "In-ceiling speakers (pair)", "1", "$299.00"],
        ["Equipment Rack", "Triad", "TS-PAMP8-100", "8-zone amplifier", "1", "$1,999.00"],
        ["", "Sonos", "S23", "Port network audio streamer", "1", "$449.00"],
        ["", "Control4", "C4-CORE5", "CORE 5 controller", "1", "$1,250.00"],
        ["", "Araknis", "AN-310-SW-16-POE", "16-port PoE+ gigabit switch", "1", "$899.00"],
        ["", "", "", "Installation and programming", "1", "$2,400.00"],
    ])
    runs += body
    runs += [(340, y - 6, 9, True, "Subtotal"), (540, y - 6, 9, True, "$12,890.00")]
    runs.append((40, y - 40, 9, False, "This proposal is valid for 30 days. Equipment prices are subject to change without notice and include standard shipping."))
    return pdf([runs])


def room_headings():
    cols = [40, 80, 180, 290, 520]
    head = [(x, 690, 9, True, h) for x, h in zip(cols, ["Qty", "Manufacturer", "Part Number", "Description", "Ext. Price"])]
    p1 = front("Sample Systems Quote", ["Client: Sample Household", "Quote 7781"]) + head
    y = 668
    p1.append((40, y, 10, True, "THEATER"))
    body, y = table(y - 15, cols, [
        ["1", "Epson", "LS12000", "4K PRO-UHD laser projector", "$4,999.00"],
        ["1", "Denon", "AVR-A1H", "15.4 channel 8K AV receiver", "$6,499.00"],
        ["1", "Kaleidescape", "STRATO-V", "4K movie player", "$5,995.00"],
        ["2", "Control4", "C4-KCB", "Keypad, 2-button, white", "$380.00"],
    ], step=13)
    p1 += body
    # The keypad's description wraps onto a second line, close under it.
    p1.append((290, y + 3, 9, False, "includes faceplate and color kit"))
    y -= 22
    p1.append((40, y, 10, True, "Primary Bedroom"))
    body, y = table(y - 15, cols, [
        ["1", "LG", "OLED55C3PUA", "55\" OLED TV", "$1,499.00"],
        ["1", "Roku", "3820R", "Roku Express 4K+", "$39.00"],
        ["1", "Lutron", "RRD-6CL", "Paddle dimmer, 600W", "$89.00"],
    ], step=13)
    p1 += body
    p2 = [(x, 740, 9, True, h) for x, h in zip(cols, ["Qty", "Manufacturer", "Part Number", "Description", "Ext. Price"])]
    p2.append((40, 718, 10, True, "Patio"))
    body, y = table(703, cols, [["2", "Sonance", "PS-S63T", "Patio Series speakers (pair)", "$1,198.00"]], step=13)
    p2 += body
    p2.append((40, y - 9, 10, True, "Front Door"))
    body, y = table(y - 24, cols, [["1", "Ring", "DBP2-X1", "Video doorbell", "$249.00"]], step=13)
    p2 += body
    p2 += [(290, y - 10, 9, True, "Total"), (520, y - 10, 9, True, "$20,947.00")]
    return pdf([p1, p2])


def room_lines():
    runs = front("Home Automation Proposal", ["Prepared for: Sample Family"])
    y = 700
    for size, b, text in [
        (9, False, "Living Room: Samsung QN65Q80C TV; Apple TV 4K; Sonos Arc soundbar"),
        (10, True, "Kitchen:"),
        (9, False, "- 2x Control4 C4-KD120 keypad, 6-button"),
        (9, False, "- Lutron RRD-6CL dimmer x3"),
        (9, False, "\u2022 ecobee EB-STATE6-01 smart thermostat"),
        (10, True, "Office"),
        (9, False, "Control4 C4-T5IW8 8\" in-wall touch screen"),
        (9, False, "In-ceiling speakers (pair)"),
        (9, False, "Notes: All equipment includes a one year warranty."),
    ]:
        y -= 6 if b else 0
        runs.append((40, y, size, b, text))
        y -= 14
    return pdf([runs])


if __name__ == "__main__":
    for name, make in [("rooms-in-column.pdf", rooms_in_column), ("room-headings.pdf", room_headings), ("room-lines.pdf", room_lines)]:
        with open(os.path.join(HERE, name), "wb") as f:
            f.write(make())
        print("wrote", name)
