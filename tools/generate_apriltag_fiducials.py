#!/usr/bin/env python3
"""
Generate exact 1:1 printable 150.0 mm AprilTag 36h11 fiducial cards (IDs 0-9) for
Sentinel Digital Twin cross-session ARKit, LiDAR, and photogrammetry registration.

Specifications:
  - Family: AprilRobotics tag36h11 (official 36-bit codes & rotational quadrant bit_x/bit_y)
  - Black outer border span (width_at_border = 8 cells): EXACTLY 150.0 mm x 150.0 mm
  - Cell pitch: 18.75 mm
  - Quiet zone: 1-cell (18.75 mm) white margin all around (total 187.5 mm x 187.5 mm)
  - Paper size: US Letter (215.9 mm x 279.4 mm) — print at 100% / "Actual Size" (NO scaling!)
  - Includes a 100.0 mm ruler verification bar on every page so physical scale can be verified
    with a tape measure or caliper before taping to walls/doorways.
"""

from pathlib import Path
from reportlab.lib.pagesizes import letter
from reportlab.lib.units import mm
from reportlab.pdfgen import canvas


# Official AprilRobotics tag36h11.c codedata[0..9]
TAG36H11_CODES = [
    0x0000000D7E00984B,  # ID 0
    0x0000000DDA664CA7,  # ID 1
    0x0000000DC4A1C821,  # ID 2
    0x0000000E17B470E9,  # ID 3
    0x0000000EF91D01B1,  # ID 4
    0x0000000F429CDD73,  # ID 5
    0x000000005DA29225,  # ID 6
    0x000000005D5E56E3,  # ID 7
    0x00000000787A27EB,  # ID 8
    0x0000000079A40557,  # ID 9
]

SUGGESTED_DEPLOYMENTS = [
    "Ground Floor Main Hallway / Foyer Spine Anchor",
    "Ground Floor Stairwell Lower Landing Bridge",
    "Upper Floor Stairwell Upper Landing Bridge",
    "Basement / Lower Stairwell Landing Bridge",
    "Mechanical / Utility Room — Main Electrical Panel Wall",
    "Mechanical / Utility Room — Main Water Shutoff / Plumbing Wall",
    "Kitchen / Primary Open Living Area Anchor",
    "Garage / Interior-to-Exterior Doorway Tie",
    "Exterior Front / Primary Entry Doorway Tie",
    "Exterior Rear / Deck Doorway Tie (or Spare)",
]


def tag36h11_bit_coords() -> list[tuple[int, int]]:
    """
    Exact AprilRobotics tag36h11 bit_x[0..35], bit_y[0..35] within the 8x8 border frame (0..7).
    Quadrant 0 (9 bits) rotated 90 deg clockwise 4 times around the 8x8 center: (x, y) -> (7 - y, x).
    """
    q0 = [
        (1, 1), (2, 1), (3, 1), (4, 1), (5, 1),
        (2, 2), (3, 2), (4, 2),
        (3, 3),
    ]
    coords: list[tuple[int, int]] = []
    cur = list(q0)
    for _ in range(4):
        coords.extend(cur)
        cur = [(7 - y, x) for (x, y) in cur]
    assert len(coords) == 36
    assert len(set(coords)) == 36, "Duplicate bit coordinate!"
    assert all(1 <= x <= 6 and 1 <= y <= 6 for x, y in coords)
    return coords


def render_tag36h11_grid(tag_id: int) -> list[list[int]]:
    """
    Build the 10x10 tag36h11 binary grid (1 = white, 0 = black), top-to-bottom row y in 0..9.
    - Cells y in {0, 9} or x in {0, 9}: outer white quiet zone (1)
    - Cells y in {1, 8} or x in {1, 8}: black fiducial border (0)
    - Interior 6x6 cells (x in 2..7, y in 2..7): 36 payload bits mapped from codedata[tag_id]
    """
    code = TAG36H11_CODES[tag_id]
    grid = [[1 for _ in range(10)] for _ in range(10)]
    for y in range(1, 9):
        for x in range(1, 9):
            grid[y][x] = 0
    coords = tag36h11_bit_coords()
    for i, (bx, by) in enumerate(coords):
        bit = (code >> (35 - i)) & 1
        grid[by + 1][bx + 1] = bit

    # Round-trip decode self-check
    decoded = 0
    for i, (bx, by) in enumerate(coords):
        decoded = (decoded << 1) | grid[by + 1][bx + 1]
    assert decoded == code, f"Round-trip bit decode mismatch for tag {tag_id}"
    return grid


def generate_pdf(output_pdf: Path, black_border_mm: float = 150.0) -> None:
    output_pdf.parent.mkdir(parents=True, exist_ok=True)
    page_w, page_h = letter
    c = canvas.Canvas(str(output_pdf), pagesize=letter)
    c.setTitle("Sentinel Digital Twin — AprilTag 36h11 150mm Fiducial Cards (IDs 0-9)")
    c.setAuthor("Sentinel Digital Twin Project")

    cell_mm = black_border_mm / 8.0
    total_tag_mm = cell_mm * 10.0  # 187.5 mm including 1-cell white quiet zone

    for tag_id in range(len(TAG36H11_CODES)):
        grid = render_tag36h11_grid(tag_id)

        # Header
        c.setFont("Helvetica-Bold", 13)
        c.drawCentredString(
            page_w / 2.0,
            page_h - 16 * mm,
            f"SENTINEL DIGITAL TWIN  |  APRILTAG 36h11  |  ID {tag_id:02d}  |  150.0 mm",
        )
        c.setFont("Helvetica", 9)
        c.drawCentredString(
            page_w / 2.0,
            page_h - 21.5 * mm,
            "PRINT AT 100% / ACTUAL SIZE (DO NOT FIT TO PAGE) — VERIFY 100.0 mm SCALE BAR BELOW",
        )

        # Center the 10x10 tag horizontally, positioned nicely in upper-middle of page
        tag_x0 = (page_w - total_tag_mm * mm) / 2.0
        tag_y0 = page_h - 28 * mm - total_tag_mm * mm  # bottom-left of 10x10 quiet zone

        # Faint cut/quiet-zone boundary outline (light gray so it never interferes with detector)
        c.setStrokeColorRGB(0.80, 0.80, 0.80)
        c.setLineWidth(0.3)
        c.rect(tag_x0, tag_y0, total_tag_mm * mm, total_tag_mm * mm, stroke=1, fill=0)

        # Draw 10x10 cells (grid[0] is top row -> ReportLab y grows upward!)
        c.setFillColorRGB(0.0, 0.0, 0.0)
        for row in range(10):
            for col in range(10):
                if grid[row][col] == 0:
                    cx = tag_x0 + col * cell_mm * mm
                    cy = tag_y0 + (9 - row) * cell_mm * mm
                    # Slight 0.02 mm overlap prevents hairline PDF anti-aliasing seams between black squares
                    c.rect(cx - 0.01 * mm, cy - 0.01 * mm, (cell_mm + 0.02) * mm, (cell_mm + 0.02) * mm, stroke=0, fill=1)

        # Subtle center crosshair tick marks OUTSIDE the white quiet zone (for tape/laser alignment!)
        c.setStrokeColorRGB(0.35, 0.35, 0.35)
        c.setLineWidth(0.5)
        mid_x = tag_x0 + (total_tag_mm / 2.0) * mm
        mid_y = tag_y0 + (total_tag_mm / 2.0) * mm
        tick = 4.0 * mm
        c.line(mid_x, tag_y0 - 1.5 * mm, mid_x, tag_y0 - 1.5 * mm - tick)
        c.line(mid_x, tag_y0 + total_tag_mm * mm + 1.5 * mm, mid_x, tag_y0 + total_tag_mm * mm + 1.5 * mm + tick)
        c.line(tag_x0 - 1.5 * mm, mid_y, tag_x0 - 1.5 * mm - tick, mid_y)
        c.line(tag_x0 + total_tag_mm * mm + 1.5 * mm, mid_y, tag_x0 + total_tag_mm * mm + 1.5 * mm + tick, mid_y)

        # 100.0 mm physical print verification scale bar
        bar_y = 38 * mm
        bar_x0 = (page_w - 100.0 * mm) / 2.0
        c.setStrokeColorRGB(0.0, 0.0, 0.0)
        c.setLineWidth(1.0)
        c.line(bar_x0, bar_y, bar_x0 + 100.0 * mm, bar_y)
        for tick_mm in range(0, 101, 10):
            th = 3.5 * mm if tick_mm % 50 == 0 else 2.0 * mm
            tx = bar_x0 + tick_mm * mm
            c.line(tx, bar_y - th / 2.0, tx, bar_y + th / 2.0)
        c.setFont("Helvetica", 8)
        c.drawCentredString(page_w / 2.0, bar_y - 5.5 * mm, "100.0 mm Scale Verification Bar (Black Outer Square = 150.0 mm x 150.0 mm)")

        # Field metadata block
        box_y = 14 * mm
        c.setStrokeColorRGB(0.55, 0.55, 0.55)
        c.setLineWidth(0.5)
        c.rect(20 * mm, box_y, page_w - 40 * mm, 16 * mm, stroke=1, fill=0)
        c.setFont("Helvetica-Bold", 8.5)
        c.drawString(23 * mm, box_y + 11 * mm, f"Family: tag36h11   |   Tag ID: {tag_id}   |   Black Border: 150.0 mm   |   Code: 0x{TAG36H11_CODES[tag_id]:09x}")
        c.setFont("Helvetica", 8)
        c.drawString(23 * mm, box_y + 6.5 * mm, f"Suggested Placement: {SUGGESTED_DEPLOYMENTS[tag_id]}")
        c.drawString(23 * mm, box_y + 2.2 * mm, "Control Point ID: ________________________   Floor/Room: ________________   Height to Center (mm): ________")

        c.showPage()

    c.save()


if __name__ == "__main__":
    repo_root = Path(__file__).resolve().parents[1]
    out_pdf = repo_root / "docs" / "fiducials" / "sentinel_apriltag_36h11_150mm_ids_00_09.pdf"
    generate_pdf(out_pdf)
    print(f"GENERATED_OK: {out_pdf} ({out_pdf.stat().st_size} bytes)")
