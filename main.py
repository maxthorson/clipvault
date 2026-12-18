"""
main.py — Clipvault Desktop App
Run with: python main.py
"""

import os
import sys
import threading
import subprocess
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox

import customtkinter as ctk
from PIL import Image, ImageDraw

import database as db
import search as srch
import ai_analyzer as ai
import indexer as idx

# ── App-wide theme ────────────────────────────────────────────────────────────
ctk.set_appearance_mode("Dark")
ctk.set_default_color_theme("blue")

BG       = "#0d0f14"
SIDEBAR  = "#12151c"
CARD     = "#181c26"
CARD_HOV = "#1f243a"
BORDER   = "#252a38"
ACCENT   = "#7c5cfc"   # purple
ACCENT2  = "#00d4aa"   # teal (secondary)
SUCCESS  = "#2ecc71"
WARN     = "#f39c12"
DANGER   = "#e74c3c"
TEXT     = "#e8edf5"
MUTED    = "#5a6480"
FONT_H1  = ("Helvetica", 22, "bold")
FONT_H2  = ("Helvetica", 15, "bold")
FONT_H3  = ("Helvetica", 13, "bold")
FONT_LBL = ("Helvetica", 12)
FONT_SM  = ("Helvetica", 10)
FONT_XS  = ("Helvetica", 9)
FONT_MONO= ("Courier", 10)

PLACEHOLDER_COLOR = "#2a2f42"


def _placeholder_image(w=320, h=180) -> ctk.CTkImage:
    """Create a dark placeholder image for clips without thumbnails."""
    img = Image.new("RGB", (w, h), color=PLACEHOLDER_COLOR)
    draw = ImageDraw.Draw(img)
    draw.rectangle([0, 0, w - 1, h - 1], outline="#3a4060", width=1)
    draw.text((w // 2 - 12, h // 2 - 8), "🎬", fill="#3a4060")
    return ctk.CTkImage(img, size=(w, h))


def _load_thumbnail(path: str, size=(280, 158)) -> ctk.CTkImage:
    try:
        img = Image.open(path).convert("RGB")
        img.thumbnail(size, Image.LANCZOS)
        # Pad to exact size
        bg  = Image.new("RGB", size, PLACEHOLDER_COLOR)
        x   = (size[0] - img.width)  // 2
        y   = (size[1] - img.height) // 2
        bg.paste(img, (x, y))
        return ctk.CTkImage(bg, size=size)
    except Exception:
        return _placeholder_image(*size)


def _game_color(game: str) -> str:
    colors = {
        "valorant":      "#ff4655",
        "marvel rivals": "#e63946",
        "minecraft":     "#5cb85c",
        "fortnite":      "#9b59b6",
        "apex legends":  "#da3b01",
        "cs:go":         "#f0a500",
        "cs2":           "#f0a500",
        "overwatch":     "#f99e1a",
    }
    return colors.get(game.lower(), ACCENT)


# ══════════════════════════════════════════════════════════════════════════════
#  Progress Window (Toplevel)
# ══════════════════════════════════════════════════════════════════════════════

class ProgressWindow(ctk.CTkToplevel):
    def __init__(self, parent):
        super().__init__(parent)
        self.title("Clipvault — Indexing")
        self.geometry("660x520")
        self.resizable(False, False)
        self.configure(fg_color=BG)
        self.grab_set()   # modal
        self._cancelled = threading.Event()

        # Phase label
        self.phase_label = ctk.CTkLabel(self, text="Preparing...", font=FONT_H2,
                                         text_color=ACCENT)
        self.phase_label.pack(pady=(20, 4), padx=24, anchor="w")

        # Overall progress bar
        self.progress_bar = ctk.CTkProgressBar(self, width=610, height=8,
                                                fg_color=BORDER, progress_color=ACCENT)
        self.progress_bar.pack(pady=(0, 4), padx=24)
        self.progress_bar.set(0)

        # Current clip label
        self.clip_label = ctk.CTkLabel(self, text="", font=FONT_SM,
                                        text_color=MUTED)
        self.clip_label.pack(padx=24, anchor="w")

        # Step detail
        self.step_label = ctk.CTkLabel(self, text="", font=FONT_XS,
                                        text_color=MUTED)
        self.step_label.pack(padx=24, anchor="w", pady=(0, 8))

        # Log
        log_frame = ctk.CTkFrame(self, fg_color=SIDEBAR, corner_radius=8,
                                  border_width=1, border_color=BORDER)
        log_frame.pack(fill="both", expand=True, padx=24, pady=(0, 10))

        self.log_box = ctk.CTkTextbox(log_frame, font=FONT_MONO, wrap="word",
                                       fg_color=SIDEBAR, text_color=TEXT,
                                       state="disabled")
        self.log_box.pack(fill="both", expand=True, padx=4, pady=4)

        # Cancel button
        self.cancel_btn = ctk.CTkButton(
            self, text="Cancel Indexing", fg_color=DANGER, hover_color="#c0392b",
            font=FONT_LBL, height=36, command=self._cancel
        )
        self.cancel_btn.pack(pady=(0, 16))

        self.protocol("WM_DELETE_WINDOW", self._cancel)

    def _cancel(self):
        self._cancelled.set()
        self.cancel_btn.configure(text="Cancelling...", state="disabled")

    @property
    def cancel_event(self):
        return self._cancelled

    def set_phase(self, text: str, total: int):
        self.phase_label.configure(text=text)
        self._total = total

    def set_progress(self, current: int, total: int, clip_name: str, step: str):
        if total > 0:
            self.progress_bar.set(current / total)
        self.clip_label.configure(text=f"  Clip {current}/{total}: {clip_name}")
        self.step_label.configure(text=f"  ↳ {step}")

    def add_log(self, message: str, level: str = "info"):
        color_map = {"ok": SUCCESS, "warn": WARN, "err": DANGER, "info": MUTED}
        color = color_map.get(level, TEXT)
        tag = f"lvl_{level}"
        self.log_box.configure(state="normal")
        self.log_box.tag_config(tag, foreground=color)
        self.log_box.insert("end", message + "\n", tag)
        self.log_box.configure(state="disabled")
        self.log_box.see("end")

    def finish(self):
        self.progress_bar.set(1.0)
        self.cancel_btn.configure(text="Close", state="normal",
                                   fg_color=ACCENT, hover_color="#6040e0",
                                   command=self.destroy)


# ══════════════════════════════════════════════════════════════════════════════
#  Debug Window — single clip full-pipeline test
# ══════════════════════════════════════════════════════════════════════════════

class DebugWindow(ctk.CTkToplevel):
    """
    Runs ONE clip through the entire indexing pipeline with maximum
    verbosity, so you can verify vision analysis, multi-track audio
    detection, transcription, and tag synthesis are all working before
    committing to a full multi-hour library run.
    """
    def __init__(self, parent, save_to_library: bool):
        super().__init__(parent)
        self.title("Clipvault — Debug: Single Clip Test")
        self.geometry("860x680")
        self.minsize(680, 480)
        self.configure(fg_color=BG)
        self.grab_set()
        self._cancelled = threading.Event()

        header = ctk.CTkLabel(self, text="🐛 Debug Mode — Single Clip Test",
                               font=FONT_H2, text_color=ACCENT2)
        header.pack(pady=(20, 2), padx=24, anchor="w")

        save_text = ("Will save to your library when finished."
                     if save_to_library else
                     "Test only — nothing will be written to your library.")
        ctk.CTkLabel(self, text=save_text, font=FONT_SM,
                      text_color=MUTED).pack(padx=24, anchor="w", pady=(0, 10))

        log_frame = ctk.CTkFrame(self, fg_color=SIDEBAR, corner_radius=8,
                                  border_width=1, border_color=BORDER)
        log_frame.pack(fill="both", expand=True, padx=24, pady=(0, 10))

        self.log_box = ctk.CTkTextbox(log_frame, font=FONT_MONO, wrap="word",
                                       fg_color=SIDEBAR, text_color=TEXT,
                                       state="disabled")
        self.log_box.pack(fill="both", expand=True, padx=4, pady=4)

        self.close_btn = ctk.CTkButton(
            self, text="Cancel", fg_color=DANGER, hover_color="#c0392b",
            font=FONT_LBL, height=36, command=self._cancel
        )
        self.close_btn.pack(pady=(0, 16))

        self.protocol("WM_DELETE_WINDOW", self._cancel)

    def _cancel(self):
        self._cancelled.set()
        self.close_btn.configure(text="Cancelling...", state="disabled")

    @property
    def cancel_event(self):
        return self._cancelled

    def add_log(self, message: str, level: str = "info"):
        color_map = {"ok": SUCCESS, "warn": WARN, "err": DANGER, "info": MUTED}
        color = color_map.get(level, TEXT)
        tag = f"lvl_{level}"
        self.log_box.configure(state="normal")
        self.log_box.tag_config(tag, foreground=color)
        self.log_box.insert("end", message + "\n", tag)
        self.log_box.configure(state="disabled")
        self.log_box.see("end")

    def finish(self):
        self.close_btn.configure(text="Close", state="normal",
                                  fg_color=ACCENT, hover_color="#6040e0",
                                  command=self.destroy)


# ══════════════════════════════════════════════════════════════════════════════
#  Onboarding Window
# ══════════════════════════════════════════════════════════════════════════════

class OnboardingWindow(ctk.CTkToplevel):
    def __init__(self, parent, on_saved):
        super().__init__(parent)
        self.title("Clipvault — First Run Setup")
        self.geometry("720x620")
        self.minsize(640, 560)
        self.configure(fg_color=BG)
        self.grab_set()
        self.on_saved = on_saved
        self.status_labels = {}

        ctk.CTkLabel(self, text="Clipvault Setup", font=FONT_H1,
                      text_color=TEXT).pack(padx=24, pady=(22, 4), anchor="w")
        ctk.CTkLabel(
            self,
            text="Check your local AI/video dependencies, then choose the folder Clipvault should index.",
            font=FONT_SM, text_color=MUTED, wraplength=660, justify="left"
        ).pack(padx=24, pady=(0, 16), anchor="w")

        body = ctk.CTkScrollableFrame(self, fg_color="transparent")
        body.pack(fill="both", expand=True, padx=24, pady=(0, 12))
        body.grid_columnconfigure(0, weight=1)

        self.system_panel = ctk.CTkFrame(body, fg_color=SIDEBAR, corner_radius=8,
                                         border_width=1, border_color=BORDER)
        self.system_panel.grid(row=0, column=0, sticky="ew")
        self.system_panel.grid_columnconfigure(1, weight=1)

        ctk.CTkLabel(self.system_panel, text="System", font=FONT_H3,
                      text_color=ACCENT2).grid(row=0, column=0, columnspan=2,
                                               padx=16, pady=(14, 8), sticky="w")
        self._status_row("gpu", "GPU", "Checking...", 1)
        self._status_row("python", "Python", "Checking...", 2)
        self._status_row("ffmpeg", "ffmpeg", "Checking...", 3)
        self._status_row("ollama", "Ollama", "Checking...", 4)
        self._status_row("packages", "Python packages", "Checking...", 5)

        folder_panel = ctk.CTkFrame(body, fg_color=SIDEBAR, corner_radius=8,
                                    border_width=1, border_color=BORDER)
        folder_panel.grid(row=1, column=0, sticky="ew", pady=(14, 0))
        folder_panel.grid_columnconfigure(0, weight=1)

        ctk.CTkLabel(folder_panel, text="Clip Folder", font=FONT_H3,
                      text_color=ACCENT2).grid(row=0, column=0, columnspan=2,
                                               padx=16, pady=(14, 8), sticky="w")
        self.dir_entry = ctk.CTkEntry(folder_panel, font=FONT_LBL, fg_color=CARD,
                                      border_color=BORDER, text_color=TEXT, height=38)
        existing = db.get_setting("clips_dir", "")
        if existing:
            self.dir_entry.insert(0, existing)
        self.dir_entry.grid(row=1, column=0, padx=(16, 8), pady=(0, 16), sticky="ew")
        ctk.CTkButton(folder_panel, text="Browse...", width=100, height=38,
                       fg_color=BORDER, hover_color=CARD,
                       command=self._browse_dir).grid(row=1, column=1, padx=(0, 16),
                                                      pady=(0, 16))

        buttons = ctk.CTkFrame(self, fg_color="transparent")
        buttons.pack(fill="x", padx=24, pady=(0, 18))
        ctk.CTkButton(buttons, text="Skip for now", fg_color="transparent",
                       hover_color=BORDER, border_width=1, border_color=BORDER,
                       text_color=MUTED, width=130, height=38,
                       command=self.destroy).pack(side="left")
        ctk.CTkButton(buttons, text="Save and Start", fg_color=ACCENT,
                       hover_color="#6040e0", width=150, height=38,
                       command=self._save).pack(side="right")

        threading.Thread(target=self._load_report, daemon=True).start()

    def _status_row(self, key, label, value, row):
        ctk.CTkLabel(self.system_panel, text=label, font=FONT_LBL,
                      text_color=MUTED).grid(row=row, column=0, padx=16, pady=5, sticky="w")
        lbl = ctk.CTkLabel(self.system_panel, text=value, font=FONT_LBL,
                            text_color=MUTED, anchor="w", justify="left", wraplength=470)
        lbl.grid(row=row, column=1, padx=(0, 16), pady=5, sticky="ew")
        self.status_labels[key] = lbl

    def _load_report(self):
        report = ai.get_system_report()
        self.after(0, lambda: self._render_report(report))

    def _render_report(self, report):
        gpu = report["gpu"]
        gpu_text = f"{gpu['name']} ({gpu['vram_gb']}, {gpu['source']})" if gpu["available"] else gpu["name"]
        self.status_labels["gpu"].configure(
            text=gpu_text, text_color=SUCCESS if gpu["available"] else WARN)
        self.status_labels["python"].configure(
            text=f"{report['python']} at {report['executable']}", text_color=SUCCESS)
        self.status_labels["ffmpeg"].configure(
            text=report["ffmpeg"]["message"],
            text_color=SUCCESS if report["ffmpeg"]["ok"] else DANGER)
        self.status_labels["ollama"].configure(
            text=report["ollama"]["message"],
            text_color=SUCCESS if report["ollama"]["ok"] else DANGER)
        missing = [p["name"] for p in report["packages"] if not p["ok"]]
        if missing:
            self.status_labels["packages"].configure(
                text="Missing: " + ", ".join(missing), text_color=DANGER)
        else:
            self.status_labels["packages"].configure(text="All required packages found", text_color=SUCCESS)

    def _browse_dir(self):
        path = filedialog.askdirectory(title="Select your clips folder")
        if path:
            self.dir_entry.delete(0, "end")
            self.dir_entry.insert(0, path)

    def _save(self):
        clips_dir = self.dir_entry.get().strip()
        if not clips_dir or not Path(clips_dir).exists():
            messagebox.showerror("Clipvault", "Choose an existing clips folder before continuing.")
            return
        db.set_setting("clips_dir", clips_dir)
        db.set_setting("onboarding_complete", "1")
        self.destroy()
        self.on_saved()


# ══════════════════════════════════════════════════════════════════════════════
#  Clip Card Widget
# ══════════════════════════════════════════════════════════════════════════════

class ClipCard(ctk.CTkFrame):
    THUMB_W, THUMB_H = 280, 158

    def __init__(self, parent, clip: dict, **kwargs):
        super().__init__(parent, fg_color=CARD, corner_radius=10,
                         border_width=1, border_color=BORDER, **kwargs)
        self.clip     = clip
        self.filepath = clip.get("filepath", "")
        self._build()
        self.bind_all_children("<Button-1>", self._on_click)
        self.bind("<Double-Button-1>", self._on_double)
        self.bind("<Enter>", self._on_enter)
        self.bind("<Leave>",  self._on_leave)

    def _build(self):
        clip = self.clip

        # Thumbnail
        thumb_path = clip.get("thumbnail_path", "")
        if thumb_path and Path(thumb_path).exists():
            img = _load_thumbnail(thumb_path, (self.THUMB_W, self.THUMB_H))
        else:
            img = _placeholder_image(self.THUMB_W, self.THUMB_H)
        thumb_lbl = ctk.CTkLabel(self, image=img, text="")
        thumb_lbl.image = img
        thumb_lbl.pack(fill="x")

        # Body
        body = ctk.CTkFrame(self, fg_color="transparent")
        body.pack(fill="x", padx=10, pady=(6, 4))

        # Game badge
        game = clip.get("game", "Unknown")
        if game and game != "Unknown":
            badge = ctk.CTkLabel(body, text=f"  {game}  ",
                                  font=FONT_XS, fg_color=_game_color(game),
                                  corner_radius=4, text_color="white")
            badge.pack(anchor="w", pady=(0, 4))

        # Cleaned title (strip game name + underscores from filename)
        raw  = clip.get("filename", "")
        meta_date  = clip.get("display_date", "")
        meta_time  = clip.get("display_time", "")
        title_line = f"{meta_date}  {meta_time}".strip() if (meta_date or meta_time) else raw[:40]

        ctk.CTkLabel(body, text=title_line, font=FONT_H3,
                      text_color=TEXT, anchor="w",
                      wraplength=256).pack(anchor="w")

        # Characters / locations
        chars = clip.get("characters", "")
        locs  = clip.get("locations",  "")
        detail = "  •  ".join(filter(None, [chars[:30], locs[:30]]))
        if detail:
            ctk.CTkLabel(body, text=detail, font=FONT_XS,
                          text_color=MUTED, anchor="w").pack(anchor="w", pady=(2, 0))

        # Tags preview
        tags = [t.strip() for t in clip.get("all_tags", "").split(",") if t.strip()][:5]
        if tags:
            tag_frame = ctk.CTkFrame(body, fg_color="transparent")
            tag_frame.pack(anchor="w", pady=(4, 0), fill="x")
            for tag in tags:
                ctk.CTkLabel(tag_frame, text=tag, font=FONT_XS,
                              fg_color=BORDER, corner_radius=4,
                              text_color=MUTED, padx=5, pady=1).pack(
                                  side="left", padx=(0, 3))

        # Footer
        footer = ctk.CTkFrame(self, fg_color="transparent")
        footer.pack(fill="x", padx=10, pady=(4, 8))
        dur = clip.get("duration", 0)
        dur_str = f"{int(dur//60)}:{int(dur%60):02d}" if dur else ""
        ctk.CTkLabel(footer, text=dur_str, font=FONT_XS,
                      text_color=MUTED).pack(side="left")
        ctk.CTkLabel(footer, text="Click to open folder  →",
                      font=FONT_XS, text_color=MUTED).pack(side="right")

    def bind_all_children(self, event, callback):
        self.bind(event, callback)
        for child in self.winfo_children():
            try:
                child.bind(event, callback)
            except Exception:
                pass

    def _on_enter(self, _):
        self.configure(fg_color=CARD_HOV, border_color=ACCENT)

    def _on_leave(self, _):
        self.configure(fg_color=CARD, border_color=BORDER)

    def _on_click(self, _):
        fp = self.filepath
        if not fp or not Path(fp).exists():
            return
        folder = str(Path(fp).parent)
        try:
            if sys.platform == "win32":
                subprocess.Popen(["explorer", "/select,", fp])
            elif sys.platform == "darwin":
                subprocess.Popen(["open", "-R", fp])
            else:
                subprocess.Popen(["xdg-open", folder])
        except Exception:
            pass

    def _on_double(self, _):
        fp = self.filepath
        if fp and Path(fp).exists():
            try:
                os.startfile(fp) if sys.platform == "win32" else subprocess.Popen(["open", fp])
            except Exception:
                pass


# ══════════════════════════════════════════════════════════════════════════════
#  Main Application
# ══════════════════════════════════════════════════════════════════════════════

class ClipvaultApp(ctk.CTk):
    PAGE_SIZE = 48

    def __init__(self):
        super().__init__()
        db.init()

        self.title("Clipvault")
        self.geometry("1360x820")
        self.minsize(1100, 680)
        self.configure(fg_color=BG)

        self._page        = 0
        self._game_filter = ""
        self._all_clips   = []
        self._search_mode = False
        self._indexing    = False

        self._build_layout()
        self._refresh_stats()
        self._check_system_status()
        self._load_browse(reset=True)
        self.after(300, self._maybe_show_onboarding)

    # ── Layout ────────────────────────────────────────────────────────────────

    def _build_layout(self):
        self.grid_columnconfigure(1, weight=1)
        self.grid_rowconfigure(0, weight=1)

        self._build_sidebar()
        self._build_content()

    def _build_sidebar(self):
        sb = ctk.CTkFrame(self, width=240, fg_color=SIDEBAR,
                           corner_radius=0, border_width=0)
        sb.grid(row=0, column=0, sticky="nsew")
        sb.grid_propagate(False)
        sb.grid_rowconfigure(5, weight=1)

        # Logo
        logo_frame = ctk.CTkFrame(sb, fg_color="transparent")
        logo_frame.grid(row=0, column=0, padx=16, pady=(20, 16), sticky="w")
        ctk.CTkLabel(logo_frame, text="🎬", font=("Helvetica", 28)).pack(side="left")
        ctk.CTkLabel(logo_frame, text="Clipvault", font=("Helvetica", 20, "bold"),
                      text_color=TEXT).pack(side="left", padx=8)

        # Nav buttons
        nav = ctk.CTkFrame(sb, fg_color="transparent")
        nav.grid(row=1, column=0, padx=8, sticky="ew")

        self.browse_btn = self._nav_btn(nav, "  📁  Browse", self._show_browse)
        self.browse_btn.pack(fill="x", pady=2)
        self._nav_btn(nav, "  🔍  Search", self._show_search).pack(fill="x", pady=2)
        self._nav_btn(nav, "  ⚙   Settings", self._show_settings).pack(fill="x", pady=2)

        # Separator
        ctk.CTkFrame(sb, height=1, fg_color=BORDER).grid(
            row=2, column=0, padx=16, pady=12, sticky="ew")

        # Stats
        self.stats_frame = ctk.CTkFrame(sb, fg_color="transparent")
        self.stats_frame.grid(row=3, column=0, padx=16, sticky="ew")
        self.stats_label = ctk.CTkLabel(self.stats_frame, text="Loading...",
                                         font=FONT_SM, text_color=MUTED,
                                         justify="left", anchor="w")
        self.stats_label.pack(anchor="w")

        # Game filter pills
        self.game_filter_frame = ctk.CTkScrollableFrame(
            sb, fg_color="transparent", height=200, scrollbar_button_color=BORDER)
        self.game_filter_frame.grid(row=4, column=0, padx=8, sticky="ew")

        # Spacer
        ctk.CTkFrame(sb, fg_color="transparent").grid(row=5, column=0, sticky="nsew")

        # Bottom: system status + index button
        bottom = ctk.CTkFrame(sb, fg_color="transparent")
        bottom.grid(row=6, column=0, padx=8, pady=(0, 12), sticky="ew")

        self.ollama_status = ctk.CTkLabel(bottom, text="⏳ Checking Ollama...",
                                           font=FONT_XS, text_color=MUTED)
        self.ollama_status.pack(anchor="w", padx=8)
        self.ffmpeg_status = ctk.CTkLabel(bottom, text="⏳ Checking ffmpeg...",
                                           font=FONT_XS, text_color=MUTED)
        self.ffmpeg_status.pack(anchor="w", padx=8)
        self.gpu_status = ctk.CTkLabel(bottom, text="⏳ Checking GPU...",
                                        font=FONT_XS, text_color=MUTED)
        self.gpu_status.pack(anchor="w", padx=8, pady=(0, 8))

        self.index_btn = ctk.CTkButton(
            bottom, text="⚡  Index New Clips",
            fg_color=ACCENT, hover_color="#6040e0", font=FONT_H3,
            height=40, corner_radius=8, command=self._start_indexing
        )
        self.index_btn.pack(fill="x", padx=4, pady=(0, 4))

        self.clear_btn = ctk.CTkButton(
            bottom, text="🗑  Clear & Re-index",
            fg_color="transparent", hover_color=BORDER,
            border_color=DANGER, border_width=1,
            text_color=DANGER, font=FONT_SM,
            height=30, corner_radius=8, command=self._clear_index
        )
        self.clear_btn.pack(fill="x", padx=4)

        self.debug_btn = ctk.CTkButton(
            bottom, text="🐛  Debug: Test One Clip",
            fg_color="transparent", hover_color=BORDER,
            border_color=ACCENT2, border_width=1,
            text_color=ACCENT2, font=FONT_SM,
            height=30, corner_radius=8, command=self._start_debug_clip
        )
        self.debug_btn.pack(fill="x", padx=4, pady=(6, 0))

    def _nav_btn(self, parent, text, cmd):
        return ctk.CTkButton(
            parent, text=text, font=FONT_LBL,
            fg_color="transparent", hover_color=BORDER,
            text_color=MUTED, anchor="w", height=36,
            corner_radius=6, command=cmd
        )

    def _build_content(self):
        self.content = ctk.CTkFrame(self, fg_color=BG, corner_radius=0)
        self.content.grid(row=0, column=1, sticky="nsew")
        self.content.grid_rowconfigure(1, weight=1)
        self.content.grid_columnconfigure(0, weight=1)

        # Header bar (shared across views)
        self.header_bar = ctk.CTkFrame(self.content, fg_color=SIDEBAR, height=54,
                                        corner_radius=0, border_width=0)
        self.header_bar.grid(row=0, column=0, sticky="ew")
        self.header_bar.grid_columnconfigure(0, weight=1)
        self.header_bar.grid_propagate(False)

        self.view_title = ctk.CTkLabel(self.header_bar, text="Browse Clips",
                                        font=FONT_H2, text_color=TEXT)
        self.view_title.grid(row=0, column=0, padx=20, pady=12, sticky="w")

        self.result_count_lbl = ctk.CTkLabel(self.header_bar, text="",
                                              font=FONT_SM, text_color=MUTED)
        self.result_count_lbl.grid(row=0, column=1, padx=20, sticky="e")

        # View frames
        self._browse_frame   = None
        self._search_frame   = None
        self._settings_frame = None
        self._active_frame   = None

    # ── View switching ────────────────────────────────────────────────────────

    def _clear_content(self):
        for widget in self.content.grid_slaves():
            if int(widget.grid_info().get("row", 0)) > 0:
                widget.grid_remove()

    def _show_browse(self):
        self._clear_content()
        self.view_title.configure(text="Browse Clips")
        self._build_browse_view()

    def _show_search(self):
        self._clear_content()
        self.view_title.configure(text="Search Clips")
        self._build_search_view()

    def _show_settings(self):
        self._clear_content()
        self.view_title.configure(text="Settings")
        self._build_settings_view()

    # ── Browse View ───────────────────────────────────────────────────────────

    def _build_browse_view(self):
        frame = ctk.CTkFrame(self.content, fg_color="transparent")
        frame.grid(row=1, column=0, sticky="nsew", padx=0, pady=0)
        frame.grid_rowconfigure(0, weight=1)
        frame.grid_columnconfigure(0, weight=1)

        self.scroll_frame = ctk.CTkScrollableFrame(
            frame, fg_color="transparent",
            scrollbar_button_color=BORDER,
            scrollbar_button_hover_color=ACCENT)
        self.scroll_frame.grid(row=0, column=0, sticky="nsew", padx=0)
        self.scroll_frame.grid_columnconfigure((0, 1, 2, 3), weight=1)

        # Load More button row
        self.load_more_frame = ctk.CTkFrame(frame, fg_color="transparent")
        self.load_more_frame.grid(row=1, column=0, pady=12)
        self.load_more_btn = ctk.CTkButton(
            self.load_more_frame, text="Load More",
            fg_color=BORDER, hover_color=CARD,
            font=FONT_LBL, width=160, height=36,
            command=self._load_more
        )

        self._load_browse(reset=True)

    def _load_browse(self, reset=False):
        if reset:
            self._page = 0
        clips = db.get_clips(self.PAGE_SIZE, self._page * self.PAGE_SIZE, self._game_filter)
        self._render_clips(clips, reset)

        total = db.get_stats()["total"]
        shown = (self._page + 1) * self.PAGE_SIZE
        self.result_count_lbl.configure(
            text=f"{min(shown, total)} of {total} clips")

        if hasattr(self, "load_more_btn"):
            if shown < total:
                self.load_more_btn.pack()
            else:
                self.load_more_btn.pack_forget()

    def _load_more(self):
        self._page += 1
        clips = db.get_clips(self.PAGE_SIZE, self._page * self.PAGE_SIZE, self._game_filter)
        self._render_clips(clips, reset=False)

    def _render_clips(self, clips: list, reset=False):
        if not hasattr(self, "scroll_frame") or not self.scroll_frame.winfo_exists():
            return

        if reset:
            for w in self.scroll_frame.winfo_children():
                w.destroy()

        if not clips and reset:
            ctk.CTkLabel(self.scroll_frame,
                          text="No clips indexed yet.\nClick ⚡ Index New Clips to get started.",
                          font=FONT_H2, text_color=MUTED,
                          justify="center").grid(row=0, column=0, columnspan=4,
                                                  pady=80)
            return

        start_row = len(self.scroll_frame.winfo_children()) // 4
        for i, clip in enumerate(clips):
            row = start_row + i // 4
            col = i % 4
            card = ClipCard(self.scroll_frame, clip, width=290)
            card.grid(row=row, column=col, padx=8, pady=8, sticky="n")

    # ── Search View ───────────────────────────────────────────────────────────

    def _build_search_view(self):
        frame = ctk.CTkFrame(self.content, fg_color="transparent")
        frame.grid(row=1, column=0, sticky="nsew")
        frame.grid_rowconfigure(2, weight=1)
        frame.grid_columnconfigure(0, weight=1)

        # Search input row
        search_row = ctk.CTkFrame(frame, fg_color=SIDEBAR, height=64,
                                   corner_radius=0)
        search_row.grid(row=0, column=0, sticky="ew")
        search_row.grid_columnconfigure(0, weight=1)
        search_row.grid_propagate(False)

        inner = ctk.CTkFrame(search_row, fg_color="transparent")
        inner.place(relx=0.5, rely=0.5, anchor="center", relwidth=0.95)

        self.search_entry = ctk.CTkEntry(
            inner,
            placeholder_text='Search — try "ace with Jett", "clutch", "Minecraft diamonds"...',
            font=FONT_LBL, height=40,
            fg_color=CARD, border_color=BORDER,
            text_color=TEXT
        )
        self.search_entry.pack(side="left", fill="x", expand=True, padx=(0, 8))
        self.search_entry.bind("<Return>", lambda _: self._run_search())

        ctk.CTkButton(inner, text="Search", width=100, height=40,
                       fg_color=ACCENT, hover_color="#6040e0",
                       font=FONT_LBL, command=self._run_search).pack(side="right")

        # Status / loading label
        self.search_status = ctk.CTkLabel(frame, text="Type a search query above.",
                                           font=FONT_SM, text_color=MUTED)
        self.search_status.grid(row=1, column=0, pady=(10, 4), sticky="w", padx=20)

        # Loading bar (hidden by default)
        self.search_progress = ctk.CTkProgressBar(frame, mode="indeterminate",
                                                   fg_color=BORDER, progress_color=ACCENT,
                                                   height=3)
        self.search_progress.grid(row=1, column=0, sticky="ew", padx=0)
        self.search_progress.grid_remove()

        # Results
        self.search_scroll = ctk.CTkScrollableFrame(
            frame, fg_color="transparent",
            scrollbar_button_color=BORDER)
        self.search_scroll.grid(row=2, column=0, sticky="nsew", padx=8, pady=4)
        self.search_scroll.grid_columnconfigure((0, 1, 2, 3), weight=1)

    def _run_search(self):
        query = self.search_entry.get().strip() if hasattr(self, "search_entry") else ""
        if not query:
            return

        is_nl = srch.is_natural_language(query)

        # Clear results
        for w in self.search_scroll.winfo_children():
            w.destroy()

        if is_nl:
            self.search_status.configure(
                text=f'Semantic search: "{query}" — analyzing with AI...')
            self.search_progress.grid()
            self.search_progress.start()
        else:
            self.search_status.configure(text=f'Searching: "{query}"...')

        def do_search():
            results = srch.combined_search(query)
            self.after(0, lambda: self._show_search_results(results, query))

        threading.Thread(target=do_search, daemon=True).start()

    def _show_search_results(self, results: list, query: str):
        if hasattr(self, "search_progress"):
            self.search_progress.stop()
            self.search_progress.grid_remove()

        if hasattr(self, "search_scroll"):
            for w in self.search_scroll.winfo_children():
                w.destroy()

        count = len(results)
        nl    = srch.is_natural_language(query)
        mode  = "semantic + keyword" if nl else "keyword"
        self.search_status.configure(
            text=f'{count} result{"s" if count != 1 else ""} for "{query}" ({mode})',
            text_color=ACCENT2 if count > 0 else MUTED)
        self.result_count_lbl.configure(text=f"{count} results")

        if not results:
            ctk.CTkLabel(self.search_scroll,
                          text="No results found. Try different keywords or a more specific description.",
                          font=FONT_LBL, text_color=MUTED).grid(row=0, column=0,
                                                                   columnspan=4, pady=60)
            return

        for i, clip in enumerate(results):
            card = ClipCard(self.search_scroll, clip, width=290)
            card.grid(row=i // 4, column=i % 4, padx=8, pady=8, sticky="n")

    # ── Settings View ─────────────────────────────────────────────────────────

    def _build_settings_view(self):
        outer = ctk.CTkScrollableFrame(self.content, fg_color="transparent")
        outer.grid(row=1, column=0, sticky="nsew", padx=0)
        outer.grid_columnconfigure(0, weight=1)

        panel = ctk.CTkFrame(outer, fg_color=SIDEBAR, corner_radius=12,
                              border_width=1, border_color=BORDER)
        panel.grid(row=0, column=0, padx=40, pady=20, sticky="ew")
        panel.grid_columnconfigure(1, weight=1)

        def heading(row, text):
            ctk.CTkLabel(panel, text=text, font=FONT_H3, text_color=ACCENT2).grid(
                row=row, column=0, columnspan=2, padx=20, pady=(16, 4), sticky="w")

        def field_label(parent, text, row):
            ctk.CTkLabel(parent, text=text, font=FONT_LBL, text_color=MUTED).grid(
                row=row, column=0, padx=20, pady=6, sticky="w")

        def field_entry(parent, row, default="") -> ctk.CTkEntry:
            e = ctk.CTkEntry(parent, font=FONT_LBL, fg_color=CARD,
                              border_color=BORDER, text_color=TEXT, height=36)
            e.insert(0, default)
            e.grid(row=row, column=1, padx=(0, 20), pady=6, sticky="ew")
            return e

        def field_select(parent, row, values, default) -> ctk.CTkOptionMenu:
            v = ctk.StringVar(value=default)
            s = ctk.CTkOptionMenu(parent, values=values, variable=v,
                                   fg_color=CARD, button_color=BORDER,
                                   dropdown_fg_color=CARD, font=FONT_LBL,
                                   text_color=TEXT, height=36)
            s.grid(row=row, column=1, padx=(0, 20), pady=6, sticky="ew")
            return s

        heading(0, "📁  Clips Directory")

        field_label(panel, "Clips folder path", 1)
        clips_dir_var = db.get_setting("clips_dir", "")
        dir_row = ctk.CTkFrame(panel, fg_color="transparent")
        dir_row.grid(row=1, column=1, padx=(0, 20), pady=6, sticky="ew")
        dir_row.grid_columnconfigure(0, weight=1)

        self.clips_dir_entry = ctk.CTkEntry(dir_row, font=FONT_LBL, fg_color=CARD,
                                             border_color=BORDER, text_color=TEXT, height=36)
        self.clips_dir_entry.insert(0, clips_dir_var or "")
        self.clips_dir_entry.grid(row=0, column=0, sticky="ew", padx=(0, 6))

        ctk.CTkButton(dir_row, text="Browse...", width=90, height=36,
                       fg_color=BORDER, hover_color=CARD,
                       command=self._browse_dir).grid(row=0, column=1)

        field_label(panel, "Note", 2)
        ctk.CTkLabel(panel, text="The thumbs folder inside your clips directory is automatically skipped.",
                      font=FONT_XS, text_color=MUTED, anchor="w").grid(
            row=2, column=1, padx=(0, 20), sticky="w")

        heading(3, "🤖  AI Models")

        field_label(panel, "Whisper model", 4)
        self.whisper_select = field_select(
            panel, 4,
            ["tiny", "base", "small", "medium", "large-v2", "large-v3"],
            db.get_setting("whisper_model", "large-v2")
        )

        field_label(panel, "Ollama vision model", 5)
        self.ollama_select = field_select(
            panel, 5,
            ["llava", "llava:13b", "llava:34b", "bakllava"],
            db.get_setting("ollama_model", "llava")
        )

        ctk.CTkLabel(panel,
                      text="LLaVA and Whisper run sequentially and are unloaded between passes to reduce VRAM pressure.",
                      font=FONT_XS, text_color=MUTED, justify="left").grid(
            row=6, column=0, columnspan=2, padx=20, pady=(4, 12), sticky="w")

        # Save button
        ctk.CTkButton(panel, text="💾  Save Settings", height=40,
                       fg_color=ACCENT, hover_color="#6040e0",
                       font=FONT_H3, command=self._save_settings).grid(
            row=7, column=0, columnspan=2, padx=20, pady=(8, 20))

    def _maybe_show_onboarding(self):
        clips_dir = db.get_setting("clips_dir", "").strip()
        complete = db.get_setting("onboarding_complete", "0") == "1"
        if complete and clips_dir and Path(clips_dir).exists():
            return
        OnboardingWindow(self, on_saved=lambda: (
            self._check_system_status(),
            self._refresh_stats(),
            self._show_browse(),
        ))

    def _browse_dir(self):
        path = filedialog.askdirectory(title="Select your clips folder")
        if path:
            self.clips_dir_entry.delete(0, "end")
            self.clips_dir_entry.insert(0, path)

    def _save_settings(self):
        clips_dir = self.clips_dir_entry.get().strip()
        db.set_setting("clips_dir", clips_dir)
        db.set_setting("whisper_model", self.whisper_select.get())
        db.set_setting("ollama_model",  self.ollama_select.get())
        if clips_dir and Path(clips_dir).exists():
            db.set_setting("onboarding_complete", "1")
        messagebox.showinfo("Clipvault", "Settings saved!")

    # ── Game filter pills ─────────────────────────────────────────────────────

    def _rebuild_game_pills(self):
        for w in self.game_filter_frame.winfo_children():
            w.destroy()

        games = db.get_all_games()
        if not games:
            return

        # "All" pill
        all_btn = ctk.CTkButton(
            self.game_filter_frame, text="All",
            fg_color=ACCENT if not self._game_filter else BORDER,
            hover_color="#6040e0", font=FONT_XS,
            height=26, corner_radius=13, width=48,
            command=lambda: self._set_game_filter("")
        )
        all_btn.pack(side="left", padx=3, pady=2)

        for game in games:
            gc = _game_color(game)
            btn = ctk.CTkButton(
                self.game_filter_frame, text=game,
                fg_color=gc if self._game_filter == game else BORDER,
                hover_color=gc, font=FONT_XS,
                height=26, corner_radius=13,
                command=lambda g=game: self._set_game_filter(g)
            )
            btn.pack(side="left", padx=3, pady=2)

    def _set_game_filter(self, game: str):
        self._game_filter = game
        self._rebuild_game_pills()
        self._show_browse()

    # ── Stats & status ────────────────────────────────────────────────────────

    def _refresh_stats(self):
        stats = db.get_stats()
        total = stats["total"]
        games = stats["games"]
        lines = [f"{total} clip{'s' if total != 1 else ''} indexed"]
        for g in games[:5]:
            lines.append(f"  {g['name']}: {g['count']}")
        self.stats_label.configure(text="\n".join(lines))
        self._rebuild_game_pills()

    def _check_system_status(self):
        def check():
            report = ai.get_system_report()
            self.after(0, lambda: self._update_status_labels(report))

        threading.Thread(target=check, daemon=True).start()

    def _update_status_labels(self, report):
        ollama_ok = report["ollama"]["ok"]
        ffmpeg_ok = report["ffmpeg"]["ok"]
        gpu = report["gpu"]
        self.ollama_status.configure(
            text=("✓ Ollama ready" if ollama_ok else "✗ Ollama offline"),
            text_color=(SUCCESS if ollama_ok else DANGER)
        )
        self.ffmpeg_status.configure(
            text=("✓ ffmpeg ready" if ffmpeg_ok else "✗ ffmpeg missing"),
            text_color=(SUCCESS if ffmpeg_ok else DANGER)
        )
        self.gpu_status.configure(
            text=(f"✓ {gpu['name']} {gpu['vram_gb']}" if gpu["available"] else "⚠ No CUDA GPU detected"),
            text_color=(SUCCESS if gpu["available"] else WARN)
        )

    # ── Indexing ──────────────────────────────────────────────────────────────

    def _start_indexing(self):
        if self._indexing:
            return

        clips_dir = db.get_setting("clips_dir", "").strip()
        if not clips_dir or not Path(clips_dir).exists():
            messagebox.showerror("Clipvault",
                                  "Clips directory not set or doesn't exist.\n"
                                  "Go to Settings and set your clips folder first.")
            return

        self._indexing = True
        self.index_btn.configure(state="disabled", text="⏳ Indexing...")

        prog_win = ProgressWindow(self)

        whisper_model = db.get_setting("whisper_model", "large-v2")
        ollama_model  = db.get_setting("ollama_model",  "llava")

        def _on_phase(name, total):
            self.after(0, lambda: prog_win.set_phase(name, total))

        def _on_progress(cur, tot, clip_name, step):
            self.after(0, lambda: prog_win.set_progress(cur, tot, clip_name, step))

        def _on_log(msg, level):
            self.after(0, lambda: prog_win.add_log(msg, level))

        def _on_complete(indexed, errors):
            def finish():
                self._indexing = False
                self.index_btn.configure(state="normal", text="⚡  Index New Clips")
                prog_win.finish()
                self._refresh_stats()
                self._load_browse(reset=True)
            self.after(0, finish)

        def run():
            idx.run_indexing(
                directory     = clips_dir,
                whisper_model = whisper_model,
                ollama_model  = ollama_model,
                on_phase      = _on_phase,
                on_progress   = _on_progress,
                on_log        = _on_log,
                on_complete   = _on_complete,
                cancel_event  = prog_win.cancel_event,
            )

        threading.Thread(target=run, daemon=True).start()


    def _clear_index(self):
        if self._indexing:
            messagebox.showwarning("Clipvault", "Cannot clear while indexing is running.")
            return
        answer = messagebox.askyesno(
            "Clipvault — Clear Index",
            "This will delete all indexed clip data so everything can be re-analyzed.\n\n"
            "Your actual video files will NOT be touched.\n\nContinue?"
        )
        if answer:
            db.clear_all()
            self._refresh_stats()
            self._show_browse()
            messagebox.showinfo("Clipvault", "Index cleared. Click ⚡ Index New Clips to re-index.")

    def _start_debug_clip(self):
        if self._indexing:
            messagebox.showwarning("Clipvault",
                                    "Cannot run a debug test while a full index is running.")
            return

        filepath = filedialog.askopenfilename(
            title="Select a control clip to test the pipeline on",
            filetypes=[("MP4 files", "*.mp4"), ("All files", "*.*")]
        )
        if not filepath:
            return

        save = messagebox.askyesno(
            "Clipvault — Debug Mode",
            "Also save this clip to your library so it shows up in Browse/Search?\n\n"
            "Choose No to just test the pipeline without affecting your library."
        )

        debug_win = DebugWindow(self, save_to_library=save)

        whisper_model = db.get_setting("whisper_model", "large-v2")
        ollama_model  = db.get_setting("ollama_model",  "llava")

        def _on_log(msg, level):
            self.after(0, lambda: debug_win.add_log(msg, level))

        def run():
            idx.run_debug_single_clip(
                filepath,
                whisper_model,
                ollama_model,
                on_log=_on_log,
                cancel_event=debug_win.cancel_event,
                save_to_library=save,
            )
            def done():
                debug_win.finish()
                if save:
                    self._refresh_stats()
                    self._load_browse(reset=True)
            self.after(0, done)

        threading.Thread(target=run, daemon=True).start()


# ── Entry point ───────────────────────────────────────────────────────────────

if __name__ == "__main__":
    app = ClipvaultApp()
    app.mainloop()
