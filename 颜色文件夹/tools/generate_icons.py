from __future__ import annotations

from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter


ROOT = Path(__file__).resolve().parents[1]
ICON_DIR = ROOT / "icons"
PRESET_DIR = ICON_DIR / "presets"
PREVIEW_PATH = ROOT / "folder-colors-preview.png"

PRESETS = {
    "classic": {
        "red": "#df6269", "orange": "#e8914f", "yellow": "#dcb54e",
        "green": "#62b97a", "blue": "#638de0", "purple": "#956fda", "gray": "#8b93a2",
    },
    "pastel": {
        "red": "#e9959b", "orange": "#edb07d", "yellow": "#e5cc83",
        "green": "#91cda1", "blue": "#94afe8", "purple": "#b39ae4", "gray": "#aeb4c0",
    },
    "vivid": {
        "red": "#ef3f4c", "orange": "#f47a24", "yellow": "#e7b416",
        "green": "#28b463", "blue": "#2f6fed", "purple": "#7f42d9", "gray": "#6b7280",
    },
    "dark": {
        "red": "#9e3f49", "orange": "#a95b2d", "yellow": "#9a7928",
        "green": "#367d4e", "blue": "#3f5f9d", "purple": "#644597", "gray": "#545b68",
    },
}

ICO_SIZES = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]


def hex_to_rgb(value: str) -> tuple[int, int, int]:
    value = value.lstrip("#")
    return tuple(int(value[index : index + 2], 16) for index in (0, 2, 4))


def mix(color: tuple[int, int, int], other: tuple[int, int, int], amount: float) -> tuple[int, int, int]:
    return tuple(round(channel * (1 - amount) + target * amount) for channel, target in zip(color, other))


def vertical_gradient(size: tuple[int, int], top: tuple[int, int, int], bottom: tuple[int, int, int]) -> Image.Image:
    width, height = size
    image = Image.new("RGBA", size)
    pixels = image.load()
    for y in range(height):
        ratio = y / max(1, height - 1)
        color = tuple(round(top[index] * (1 - ratio) + bottom[index] * ratio) for index in range(3))
        for x in range(width):
            pixels[x, y] = (*color, 255)
    return image


def make_folder(base_hex: str, canvas_size: int = 1024) -> Image.Image:
    scale = canvas_size / 256

    def p(value: int) -> int:
        return round(value * scale)

    base = hex_to_rgb(base_hex)
    dark = mix(base, (28, 35, 48), 0.25)
    deeper = mix(base, (20, 25, 35), 0.38)
    light = mix(base, (255, 255, 255), 0.13)
    bottom = mix(base, (27, 32, 43), 0.09)

    canvas = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))

    shadow = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    shadow_draw = ImageDraw.Draw(shadow)
    shadow_draw.rounded_rectangle((p(20), p(72), p(238), p(224)), radius=p(18), fill=(13, 20, 31, 82))
    shadow = shadow.filter(ImageFilter.GaussianBlur(p(7)))
    canvas.alpha_composite(shadow)

    back = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    back_draw = ImageDraw.Draw(back)
    back_draw.polygon(
        [
            (p(24), p(66)),
            (p(24), p(48)),
            (p(34), p(38)),
            (p(101), p(38)),
            (p(124), p(61)),
            (p(226), p(61)),
            (p(234), p(69)),
            (p(234), p(196)),
            (p(22), p(196)),
        ],
        fill=(*dark, 255),
    )
    back_draw.line(
        [(p(34), p(39)), (p(101), p(39)), (p(124), p(62)), (p(226), p(62))],
        fill=(*light, 170),
        width=p(2),
    )
    canvas.alpha_composite(back)

    front_mask = Image.new("L", canvas.size, 0)
    mask_draw = ImageDraw.Draw(front_mask)
    mask_draw.rounded_rectangle((p(16), p(73), p(240), p(218)), radius=p(17), fill=255)
    front = vertical_gradient(canvas.size, light, bottom)
    front.putalpha(front_mask)
    canvas.alpha_composite(front)

    detail = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    detail_draw = ImageDraw.Draw(detail)
    detail_draw.rounded_rectangle(
        (p(17), p(74), p(239), p(217)),
        radius=p(16),
        outline=(*deeper, 170),
        width=p(2),
    )
    detail_draw.line(
        [(p(30), p(82)), (p(226), p(82))],
        fill=(255, 255, 255, 72),
        width=p(2),
    )
    canvas.alpha_composite(detail)

    return canvas.resize((256, 256), Image.Resampling.LANCZOS)


def main() -> None:
    ICON_DIR.mkdir(parents=True, exist_ok=True)
    PRESET_DIR.mkdir(parents=True, exist_ok=True)
    icons: list[tuple[str, Image.Image]] = []

    for preset_name, colors in PRESETS.items():
        destination = PRESET_DIR / preset_name
        destination.mkdir(parents=True, exist_ok=True)
        for name, color in colors.items():
            image = make_folder(color)
            image.save(destination / f"{name}.png")
            image.save(destination / f"{name}.ico", format="ICO", sizes=ICO_SIZES, bitmap_format="png")
            if preset_name == "classic":
                image.save(ICON_DIR / f"{name}.png")
                image.save(ICON_DIR / f"{name}.ico", format="ICO", sizes=ICO_SIZES, bitmap_format="png")
                icons.append((name, image))

    current = ICON_DIR / "current"
    current.mkdir(parents=True, exist_ok=True)
    for name in PRESETS["classic"]:
        (current / f"{name}.ico").write_bytes((PRESET_DIR / "classic" / f"{name}.ico").read_bytes())

    preview = Image.new("RGBA", (7 * 190, 230), (32, 35, 42, 255))
    for index, (_, image) in enumerate(icons):
        preview.alpha_composite(image.resize((170, 170), Image.Resampling.LANCZOS), (index * 190 + 10, 18))
    preview.save(PREVIEW_PATH)


if __name__ == "__main__":
    main()
