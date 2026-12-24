"""Local Tesseract calls. Starting the program costs more than reading a small crop."""
from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
import threading
from concurrent.futures import Future, ThreadPoolExecutor
from pathlib import Path

WORKERS = 4
FRAMES = 24  # Frames in flight. While all wait for text, their crops share processes.
PAGES = 8
TROUBLE = OSError, subprocess.SubprocessError


def path():
    return shutil.which("tesseract") or shutil.which("tesseract", path="/opt/homebrew/bin:/usr/local/bin")


def _run(images, mode, *config, near=None):
    """Text of each image, from one process. Files are read faster than a pipe."""
    with tempfile.TemporaryDirectory(prefix="ocr-", dir=near) as folder:
        names = [str(Path(folder) / f"{i}.tif") for i in range(len(images))]
        for name, image in zip(names, images):
            image.save(name)
        output = subprocess.run([path(), "stdin", "stdout", "--psm", str(mode), *config],
                                input="\n".join(names).encode() + b"\n", capture_output=True, check=True,
                                timeout=30 * len(images), env={**os.environ, "OMP_THREAD_LIMIT": "1"}).stdout
    return output.decode("utf-8", "replace")


def read(image, mode=6, near=None):
    return _run([image], mode, near=near).splitlines()


def read_pages(images, mode, near=None):
    pages = _run(images, mode, near=near).split("\f")
    if len(pages) == len(images) + 1 and not pages[-1].strip():
        pages.pop()  # Some versions also end the last page with a form feed.
    if len(pages) != len(images):
        return [read(image, mode, near) for image in images]
    return [page.splitlines() for page in pages]


def read_rows(sheet, height, near=None):
    """Restore each label stacked on a sheet to its row, including blank rows."""
    labels = [[] for _ in range(sheet.height // height)]
    try:
        table = _run([sheet], 6, "tsv", near=near)
    except TROUBLE:
        return ["" for _ in labels]  # These name the area. Events don't need them.
    for line in table.splitlines()[1:]:
        cells = line.split("\t", 11)
        if len(cells) == 12 and cells[0] == "5":
            row = (int(cells[7]) + int(cells[9]) // 2) // height
            if 0 <= row < len(labels):
                labels[row].append(cells[-1])
    return [" ".join(words) for words in labels]


class Reader:
    """Read crops for many threads at once. An identical crop is read only once.

    Crops wait in the folder of the frames, so they are removed with them.
    A crop that can't be read counts as blank. One of them used to cost a clip
    all its events. Only when most crops fail is there something wrong to report.
    """

    def __init__(self, folder=None):
        self.folder = folder
        self.lock, self.waiting, self.known = threading.Lock(), {}, {}
        self.done = self.failed = 0
        self.pool = ThreadPoolExecutor(max_workers=WORKERS)
        self.turn = threading.Semaphore(WORKERS)

    def __enter__(self):
        return self

    def __exit__(self, *error):
        self.pool.shutdown(cancel_futures=True)

    def run(self, job, *args):
        """Do the pixel work of a few frames at a time, which needs much memory."""
        with self.turn:
            return job(*args)

    def __call__(self, image, mode=6):
        key = mode, image.mode, image.size, hashlib.sha256(image.tobytes()).digest()
        with self.lock:
            if not (text := self.known.get(key)):
                text = self.known[key] = Future()
                self.waiting.setdefault(mode, []).append((image, text))
                self.pool.submit(self._work)
        self.turn.release()
        try:
            return list(text.result())
        finally:
            self.turn.acquire()

    def _work(self):
        with self.lock:
            mode = max(self.waiting, key=lambda mode: len(self.waiting[mode]))
            batch, self.waiting[mode] = self.waiting[mode][:PAGES], self.waiting[mode][PAGES:]
        if not batch:
            return
        try:
            try:
                pages = read_pages([image for image, _ in batch], mode, self.folder)
                with self.lock:
                    self.done += len(batch)
            except TROUBLE:
                pages = [self._alone(image, mode) for image, _ in batch]
            for (_, text), lines in zip(batch, pages):
                text.set_result(lines)
        except BaseException as error:
            for _, text in batch:
                if not text.done():
                    text.set_exception(error)

    def _alone(self, image, mode):
        """One crop of a batch that failed, so that the others keep their text."""
        try:
            lines = read(image, mode, self.folder)
        except TROUBLE:
            with self.lock:
                self.failed += 1
                if not self.done or self.failed >= PAGES and self.failed > self.done / 2:
                    raise
            return []
        with self.lock:
            self.done += 1
        return lines
