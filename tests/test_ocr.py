import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import pytest

from clipvault import hud, ocr

needs_tesseract = pytest.mark.skipif(not ocr.path(), reason="Tesseract is not installed")


def page(text, size=(420, 90)):
    from PIL import Image, ImageDraw, ImageFont
    image = Image.new("L", size, 255)
    ImageDraw.Draw(image).text((20, 20), text, font=ImageFont.load_default(40), fill=0)
    return image


def test_crops_share_processes_and_equal_crops_are_read_once(monkeypatch):
    runs, first = [], threading.Event()

    def pages(images, mode, near):
        first.wait(5)
        runs.append((len(images), mode))
        return [[f"{image.getpixel((0, 0))}"] for image in images]

    monkeypatch.setattr(ocr, "read_pages", pages)
    from PIL import Image
    crops = [Image.new("L", (30, 9), shade) for shade in [*range(20), *range(20)]]
    with ocr.Reader() as read, ThreadPoolExecutor(len(crops)) as pool:
        monkeypatch.setattr(read, "turn", threading.Semaphore(len(crops)))
        jobs = [pool.submit(read.run, read, crop, 7) for crop in crops]
        while len(read.known) < 20:
            time.sleep(.01)
        first.set()
        assert [job.result() for job in jobs] == [[str(n)] for n in [*range(20), *range(20)]]
    assert sum(n for n, _ in runs) == 20 and len(runs) < 12 and max(n for n, _ in runs) <= ocr.PAGES


def test_the_page_mode_and_the_size_are_part_of_a_crop(monkeypatch):
    monkeypatch.setattr(ocr, "read_pages", lambda images, mode, near: [[f"{mode} {image.width}"] for image in images])
    from PIL import Image
    small, wide = Image.new("L", (10, 20), 255), Image.new("L", (20, 10), 255)
    with ocr.Reader() as read:
        seen = [read.run(read, image, mode) for image in (small, wide) for mode in (6, 7)]
        read.run(read, small, 6).append("changed by a caller")
        assert seen == [["6 10"], ["7 10"], ["6 20"], ["7 20"]] and read.run(read, small, 6) == ["6 10"]


def test_a_failed_process_reaches_every_waiting_frame(monkeypatch):
    def fail(images, mode, *config, near=None):
        raise subprocess.CalledProcessError(1, "tesseract")

    monkeypatch.setattr(ocr, "_run", fail)
    monkeypatch.setattr(hud, "_load", lambda frame: page("anything", (1920, 1080)).convert("RGB"))
    with pytest.raises(subprocess.CalledProcessError):
        hud.collect(["frame"] * 30, "Overwatch")


def test_a_crop_that_cannot_be_read_does_not_cost_the_others_their_text(monkeypatch):
    from PIL import Image

    def run(images, mode, *config, near=None):
        if any(image.width == 13 for image in images):
            raise subprocess.TimeoutExpired("tesseract", 30)
        return "\f".join(f"{image.width}\n" for image in images)

    monkeypatch.setattr(ocr, "_run", run)
    crops = [Image.new("L", (width, 9), 255) for width in range(10, 40)]
    with ocr.Reader() as read, ThreadPoolExecutor(len(crops)) as pool:
        monkeypatch.setattr(read, "turn", threading.Semaphore(len(crops)))
        assert read.run(read, crops[0]) == ["10"]
        assert list(pool.map(lambda crop: read.run(read, crop), crops)) == [
            [] if width == 13 else [str(width)] for width in range(10, 40)]


@needs_tesseract
def test_many_pages_read_like_single_ones():
    pages = [page("ROUND WON"), page(""), page("MATCH POINT", (520, 90)), page("BUY PHASE")]
    together = ocr.read_pages(pages, 7)
    assert together == [ocr.read(image, 7) for image in pages]
    assert [" ".join(together[i]).strip() for i in (0, 2, 3)] == ["ROUND WON", "MATCH POINT", "BUY PHASE"]


@needs_tesseract
def test_a_stacked_sheet_keeps_blank_rows():
    from PIL import Image
    sheet = Image.new("L", (420, 270), 255)
    sheet.paste(page("A Main"), (0, 0))
    sheet.paste(page("B Site"), (0, 180))
    assert ocr.read_rows(sheet, 90) == ["A Main", "", "B Site"]


def test_a_missing_page_falls_back_to_single_reads(monkeypatch):
    calls = []

    def run(images, mode, near=None):
        calls.append(len(images))
        return "one\n\ftwo\n" if len(images) == 3 else "alone\n"

    monkeypatch.setattr(ocr, "_run", run)
    assert ocr.read_pages([page("")] * 3, 6) == [["alone"]] * 3 and calls == [3, 1, 1, 1]


@needs_tesseract
def test_crops_stay_in_the_folder_of_the_frames(monkeypatch, tmp_path):
    seen, run = set(), subprocess.run

    def spy(command, **options):
        seen.update(path.rsplit("/", 2)[0] for path in options["input"].decode().split())
        return run(command, **options)

    frame = tmp_path / "frame-000001.jpg"
    page("BUY PHASE", (1920, 1080)).save(frame)
    monkeypatch.setattr(ocr.subprocess, "run", spy)
    hud.collect([frame], "Valorant")
    assert seen == {str(tmp_path)} and list(tmp_path.iterdir()) == [frame]
