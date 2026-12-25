"""Draws a made-up manga page in Japanese (for trying src/eyes.rs): python3 tests/manga_page.py OUT.png [strip]"""
import sys
from PIL import Image, ImageDraw, ImageFont

FONT = "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"
def font(n): return ImageFont.truetype(FONT, n, index=0)
def vertical(d, x, y, lines, size, ink=0):
    """Columns from right to left; x is the right edge."""
    f = font(size)
    for i, l in enumerate(lines):
        for j, c in enumerate(l):
            cx = x - (i + 1) * size * 1.25
            if c in "ー…（）「」": # these lie on their side
                g = Image.new("L", (size * 2, size * 2), 0); ImageDraw.Draw(g).text((size / 2, size / 4), c, 255, f); g = g.rotate(-90)
                d._image.paste(Image.new("L", g.size, ink), (int(cx - size / 2), int(y + j * size * 1.08 - size / 2)), g)
            elif c in "、。っょゃゅ": d.text((cx + size * .28, y + j * size * 1.08 - size * .35), c, ink, f)
            else: d.text((cx, y + j * size * 1.08), c, ink, f)
def bubble(d, box, lines, size, tail=None):
    if tail: d.polygon(tail, 255, 0)
    d.ellipse(box, 255, 0, 4)
    if tail: d.polygon(tail, 255)
    w, h = len(lines) * size * 1.25, max(map(len, lines)) * size * 1.08
    vertical(d, (box[0] + box[2] + w) / 2, (box[1] + box[3] - h) / 2, lines, size)
def person(d, x, y, r):
    d.ellipse((x - r, y - r, x + r, y + r), 250, 0, 5); d.pieslice((x - r, y - r * 1.15, x + r, y + r * .7), 170, 370, 40)
    for s in (-1, 1): d.ellipse((x + s * r * .4 - 9, y + 4, x + s * r * .4 + 9, y + 34), 0)
    d.arc((x - 18, y + r * .4, x + 18, y + r * .65), 0, 180, 0, 4); d.polygon([(x - r * 1.5, y + r * 3), (x - r * .4, y + r), (x + r * .4, y + r), (x + r * 1.5, y + r * 3)], 200, 0)

im = Image.new("L", (1125, 1600), 255); d = ImageDraw.Draw(im)
def panel(b, shade):
    d.rectangle(b, shade)
    for i in range(b[0], b[2], 14):
        for j in range(b[1], b[3], 14):
            if (i // 14 + j // 14) % 2 == 0 and shade < 240: d.ellipse((i, j, i + 4, j + 4), shade - 40)
    d.rectangle(b, None, 0, 6)
panel((40, 40, 1085, 560), 225); panel((40, 590, 600, 1060), 245); panel((630, 590, 1085, 1060), 210); panel((40, 1090, 1085, 1560), 230)
person(d, 330, 330, 80); person(d, 330, 850, 75); person(d, 860, 900, 70); person(d, 380, 1330, 80); person(d, 640, 1330, 80)
bubble(d, (760, 70, 1050, 440), ["今日は学校に", "行きたく", "ないな。"], 40)
bubble(d, (60, 70, 230, 330), ["どうしたの？"], 32)
bubble(d, (400, 610, 585, 960), ["昨日、大切な", "本をなくし", "ちゃったんだ"], 34)
bubble(d, (650, 610, 860, 850), ["えっ！", "本当に？"], 36)
bubble(d, (780, 1110, 1060, 1500), ["心配しないで。", "一緒に", "探そうよ！"], 38)
bubble(d, (60, 1110, 260, 1380), ["ありがとう", "先輩…"], 36)
d.rectangle((420, 60, 740, 130), 255, 0, 3); d.text((440, 72), "翌朝、駅の前で", 0, font(38))
d.text((880, 960), "ドドド", 0, font(64))
im.convert("RGB").save(sys.argv[1])
