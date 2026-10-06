import os
from PIL import Image, ImageDraw

SKY = (0x6E, 0xC3, 0xF5, 255)
WHITE = (255, 255, 255, 255)
HERE = os.path.dirname(__file__)
OUT = os.path.join(HERE, "..", "apps", "desktop", "assets")


def render(size):
    scale = 8
    n = size * scale
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((0, 0, n - 1, n - 1), radius=int(n * 0.22), fill=SKY)

    def circle(cx, cy, r):
        d.ellipse((n * (cx - r), n * (cy - r), n * (cx + r), n * (cy + r)), fill=WHITE)

    circle(0.36, 0.53, 0.15)
    circle(0.52, 0.43, 0.20)
    circle(0.68, 0.55, 0.14)
    d.rounded_rectangle((n * 0.22, n * 0.53, n * 0.80, n * 0.70), radius=int(n * 0.085), fill=WHITE)
    return img.resize((size, size), Image.LANCZOS)


def main():
    os.makedirs(OUT, exist_ok=True)
    big = render(256)
    big.save(os.path.join(OUT, "cloudroom.ico"), sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    big.save(os.path.join(OUT, "cloudroom-icon.png"))
    big.save(os.path.join(HERE, "..", "cloudroom-icon.png"))


main()
