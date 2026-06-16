# Clipvault
AI clip indexer that uses LLava and Whisper to analyze clip video and audio composition in order to provide searchable index for your vast library of clips.

***Disclosure***
The clipvault program has been written almost entirely with AI coding agents with small modifications, and testing conducted by a human. I did this because im dumb and stupid and don't know how to code in python

# Requirements
- Python
- ffmpeg
- Ollama

# Setup

1. Download and extract, or clone the repo
2. Once extracted, open a terminal within that folder.
3. Run `pip install -r requirements.txt` to fetch any outstanding required dependencies
	## Requirements.txt will fetch the following
	- customtkinter, the desktop UI framework
	- Pillow, thumbnail display
	- openai-whisper, local speech transcription
	- sentence-transformers, local semantic search
	- numpy, math for semantic similarity
	- requests, talks to Ollama
	*If install fails try running* 
	`pip install torch torchvision --index-url https://download.pytorch.org/whl/cu121`
4. finish the setup instructions
