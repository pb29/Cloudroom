"""setup.jpg(또는 png)를 NSIS 설치 화면 왼쪽 이미지용 BMP(164x314, 24bit)로 변환한다.

사용법:
    python tools/make_setup_bmp.py [원본이미지경로]      # 기본값: tools/setup.jpg

결과: client/src-tauri/installer/sidebar.bmp
이후 client/src-tauri/tauri.conf.json 의 bundle.windows.nsis 에 아래 한 줄을 추가한다.
    "sidebarImage": "installer/sidebar.bmp"
"""
import os
import sys

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "setup.jpg")
OUT = os.path.join(HERE, "..", "client", "src-tauri", "installer", "sidebar.bmp")
W, H = 164, 314  # NSIS(MUI) 웰컴/완료 페이지 이미지 규격


def main():
    img = Image.open(SRC).convert("RGB")
    # 비율이 다르면 가운데 기준으로 잘라서 채운다(찌그러뜨리지 않음)
    scale = max(W / img.width, H / img.height)
    resized = img.resize((round(img.width * scale), round(img.height * scale)), Image.LANCZOS)
    left = (resized.width - W) // 2
    top = (resized.height - H) // 2
    out = resized.crop((left, top, left + W, top + H))
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    out.save(OUT, format="BMP")
    print(f"saved {os.path.normpath(OUT)} ({W}x{H})")


if __name__ == "__main__":
    main()
