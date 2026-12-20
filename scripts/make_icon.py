"""Draws the Folia app icon (a sheet with a leaf-green image on it) to app-icon.png."""
from PIL import Image, ImageDraw
S = 1024
im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
d.rounded_rectangle([64, 64, S - 64, S - 64], radius=200, fill=(45, 106, 79))
# A4 sheet (210:297) with a folded corner
w, h = 470, int(470 * 297 / 210)
x0, y0 = (S - w) // 2, (S - h) // 2
fold = 120
d.polygon([(x0, y0), (x0 + w - fold, y0), (x0 + w, y0 + fold), (x0 + w, y0 + h), (x0, y0 + h)], fill=(255, 255, 255))
d.polygon([(x0 + w - fold, y0), (x0 + w - fold, y0 + fold), (x0 + w, y0 + fold)], fill=(196, 216, 204))
# Picture on the sheet: sun + hills
d.ellipse([x0 + 95, y0 + 190, x0 + 185, y0 + 280], fill=(45, 106, 79))
d.polygon([(x0 + 60, y0 + h - 140), (x0 + 200, y0 + 330), (x0 + 300, y0 + 440), (x0 + 350, y0 + 390), (x0 + w - 60, y0 + h - 140)], fill=(45, 106, 79))
im.save("app-icon.png")
