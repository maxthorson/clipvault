# ClipVault — Setup Guide

## What this app does
- Scans E:\ for MP4 clips (skips the thumbs folder automatically)
- Parses filenames like VALORANT__2026-03-15__21-53-22.mp4 for game, date, time
- Extracts 6 frames per clip and analyzes each one with LLaVA AI vision
- Extracts audio and transcribes it with Whisper
- Builds searchable tags from everything: game events (aces, clutches, spike plants),
  character/agent names, map names, on-screen text, spoken words, and more
- Stores everything locally in a SQLite database — no internet, no APIs, no cost
- Lets you search by keyword or natural language ("the clip where I clutched a 1v3")

---

## You already have installed (from before):
- ffmpeg ✓
- Ollama + llava model ✓
- Python ✓

---

## Step 1 — Put the files on your PC

Extract the zip to a permanent location. Recommended:
```
C:\Users\YourName\Documents\ClipVault\
```

You should have:
```
ClipVault\
├── main.py
├── indexer.py
├── ai_analyzer.py
├── database.py
├── search.py
├── game_knowledge.py
├── requirements.txt
└── SETUP.md  ← this file
```

---

## Step 2 — Open in VS Code

1. Open VS Code
2. File → Open Folder → select the ClipVault folder
3. Open the terminal with Ctrl + ` (backtick)

---

## Step 3 — Create virtual environment

```
python -m venv venv
```
```
venv\Scripts\activate
```
You should see (venv) at the start of the terminal line.

---

## Step 4 — Install dependencies

```
pip install -r requirements.txt
```

This installs:
- customtkinter — the desktop UI framework
- Pillow — thumbnail display
- openai-whisper — local speech transcription
- sentence-transformers — local semantic search (downloads ~90MB model on first search)
- numpy — math for semantic similarity
- requests — talks to Ollama

NOTE: If pip gives an error about torch, run this first:
```
pip install torch torchvision --index-url https://download.pytorch.org/whl/cu121
```
Then retry the requirements install.

---

## Step 5 — Make sure Ollama is running

Check your system tray (bottom right of taskbar) for the Ollama icon.
If it's not there, open Ollama from the Start Menu.

You can verify it's running by opening a browser and going to:
http://localhost:11434

If you see "Ollama is running" you're good.

---

## Step 6 — Run the app

In VS Code terminal (with (venv) active):
```
python main.py
```

A dark desktop window will open — this is your ClipVault app.

---

## Step 7 — Configure settings

1. Click ⚙ Settings in the left sidebar
2. Your Clips folder should already be set to E:\ — confirm it looks right
3. Whisper model: large-v2 is recommended for your 4070 Super (12GB VRAM)
4. Ollama model: llava (the 7B model you already downloaded)
5. Click Save Settings

---

## Step 8 — Index your clips

1. Confirm the sidebar shows ✓ Ollama ready and ✓ ffmpeg ready
2. Click ⚡ Index New Clips
3. A progress window opens showing exactly what's happening:
   - Pass 1: LLaVA analyzes 6 frames from each clip (uses GPU via Ollama)
   - Pass 2: Whisper transcribes audio (uses GPU via Python — LLaVA is unloaded first)
   - Pass 3: Semantic embeddings are generated (CPU, fast)
4. Each clip takes roughly 2-5 minutes depending on length
   (500 clips ≈ 16-40 hours — run it overnight)

---

## Step 9 — Search your clips

Keyword search (instant):
- "ace"
- "clutch"
- "jett"
- "ascent"

Natural language search (5-10 seconds, AI-powered):
- "the clip where I clutched a 1v3"
- "minecraft finding diamonds"
- "celebrating after a win"
- "spike defuse at the last second"

Results show as cards with thumbnails. 
- Single click → opens the clip's folder in Explorer
- Double click → plays the clip in your default video player

---

## Every time you want to use the app

1. Open VS Code → open the ClipVault folder
2. Terminal → venv\Scripts\activate
3. python main.py

New clips? Just click ⚡ Index New Clips again — already-indexed clips are skipped.

---

## GPU memory note

Your 4070 Super has 12GB VRAM. The app handles this automatically:
- LLaVA (vision) uses ~5GB — it runs first for ALL clips, then is unloaded
- Whisper large-v2 uses ~9GB — it runs second for ALL clips, then is unloaded
- They never run at the same time, so you won't hit an out-of-memory error

---

## Troubleshooting

"✗ Ollama offline" → Open Ollama from Start Menu, wait 30 seconds, restart the app

"✗ ffmpeg missing" → Close VS Code, reinstall ffmpeg, reopen VS Code

Clips indexing but game shows Unknown → Check that clip filenames start with the game name
  (e.g., VALORANT__date__time.mp4 or Minecraft 2026-03-15.mp4)

App crashes during indexing → Check the progress log for the error. Usually a corrupt
  video file. That clip will be skipped automatically.

Search returns nothing → Make sure clips are fully indexed (Pass 1+2+3 complete).
  Clips that only finished Pass 1 (vision_done status) won't appear in search yet.
