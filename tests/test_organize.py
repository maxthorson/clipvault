import json
import os
import sqlite3
import subprocess
import sys
from pathlib import Path

import pytest

from clipvault import hud, organize
from clipvault.domain import JobState
from clipvault.server import Backend, fake_provider_factory
from clipvault.storage import Storage


def event(kind, start=1.0, scope="player", **extra):
    return {"type": kind, "kind": kind, "title": kind.capitalize(), "start": start,
            "end": start + 2, "scope": scope, "source": "HUD", **extra}


def add_clip(storage, name, game="Unknown", events=(), done=True):
    path = storage.data_dir.parent / name
    path.write_bytes(name.encode())
    clip_id, job_id, _ = storage.discover_clip(path, "print-" + name)
    if done:
        storage.complete_clip(clip_id, {"game": game, "summary": game, "highlights": {
            "title": f"{game} clip", "events": list(events), "map_name": "", "recorded_at": ""}}, [1.0])
        storage.transition_job(job_id, JobState.COMPLETE)
    return clip_id


@pytest.fixture
def backend(tmp_path: Path):
    return Backend(Storage(tmp_path / "data"), fake_provider_factory)


def names(folders):
    return [folder["name"] for folder in folders]


OLD_ROWS = """
    INSERT INTO settings VALUES('clipsFolder','"/clips"');
    INSERT INTO clips(id,fingerprint,filepath,filename,size,mtime,game,summary)
        VALUES(7,'f7','/clips/a.mp4','a.mp4',1,1,'Valorant','kept'),(8,'f8','/clips/b.mp4','b.mp4',1,1,'PEAK','');
    INSERT INTO jobs(id,clip_id,state,pipeline_version) VALUES(3,7,'complete','2'),(4,8,'queued','2');
    INSERT INTO artifacts(clip_id,stage,input_fingerprint,provider,model_id,payload_json)
        VALUES(7,'probe','f7','p','m','{"duration":3}');
"""


def old_database(data_dir, version, monkeypatch):
    """A database as an earlier release left it, with rows in every table it had."""
    data_dir.mkdir(parents=True)
    storage = object.__new__(Storage)
    storage.db_path = data_dir / "clipvault.sqlite3"
    applied, real = [], Storage._step
    with monkeypatch.context() as patch:
        patch.setattr(Storage, "_step", staticmethod(
            lambda db, script: len(applied) < version and (applied.append(1), real(db, script))))
        storage.migrate()
    with storage.connect() as db:
        db.executescript(OLD_ROWS)
        if version >= 3:
            db.executescript("""INSERT INTO folders(id,name,position) VALUES(5,'favorites',0),(6,'Funny',1);
                INSERT INTO clip_folders(folder_id,clip_id) VALUES(5,7),(6,7),(6,8);""")
        if version >= 4:
            db.execute("INSERT INTO highlights VALUES(7,?)", (json.dumps({"title": "T", "events": []}),))
        assert db.execute("PRAGMA user_version").fetchone()[0] == version
    return storage.db_path


@pytest.mark.parametrize("version", [1, 2, 3, 4])
def test_every_older_database_migrates_without_losing_rows(tmp_path, monkeypatch, version):
    old_database(tmp_path / "data", version, monkeypatch)
    storage = Storage(tmp_path / "data")
    assert storage.get_clip(7)["summary"] == "kept"
    assert storage.get_artifact(7, "probe")["payload"] == {"duration": 3}
    assert [job["state"] for job in storage.list_jobs()] == ["complete", "queued"]
    folders = storage.list_folders()
    assert [f["kind"] for f in folders].count("favorites") == 1 and folders[0]["kind"] == "favorites"
    if version >= 3:
        # A folder the user called favorites becomes the built-in one and keeps its name.
        assert [(f["id"], f["name"], f["clip_count"]) for f in folders] == [(5, "favorites", 1), (6, "Funny", 1)]
        assert folders[1]["icon"] == "folder" and folders[1]["color"] == ""
        assert storage.list_clips()[0]["favorite"] is True
    else:
        assert names(folders) == ["Favorites"]
    assert Storage(tmp_path / "data").list_folders() == folders


def test_failed_migration_step_changes_nothing(tmp_path, monkeypatch):
    path = old_database(tmp_path / "data", 4, monkeypatch)
    real = Storage._step
    with monkeypatch.context() as patch:
        patch.setattr(Storage, "_step", staticmethod(lambda db, script: real(db, script + "; SELECT nope;")))
        with pytest.raises(sqlite3.OperationalError):
            Storage(tmp_path / "data")
    with sqlite3.connect(path) as db:
        assert db.execute("PRAGMA user_version").fetchone()[0] == 4
        assert "icon" not in [row[1] for row in db.execute("PRAGMA table_info(folders)")]
        assert not db.execute("SELECT 1 FROM sqlite_master WHERE name='runs'").fetchone()
    assert Storage(tmp_path / "data").list_folders()[0]["clip_count"] == 1


def test_a_migration_another_engine_finished_is_not_repeated(tmp_path, monkeypatch):
    path = old_database(tmp_path / "data", 3, monkeypatch)
    real = Storage._step

    def beaten(db, script):
        # The other engine opens the same library after this one read its version.
        monkeypatch.setattr(Storage, "_step", staticmethod(real))
        Storage(tmp_path / "data")
        real(db, script)

    monkeypatch.setattr(Storage, "_step", staticmethod(beaten))
    assert [f["name"] for f in Storage(tmp_path / "data").list_folders()] == ["favorites", "Funny"]
    with sqlite3.connect(path) as db:
        assert db.execute("PRAGMA user_version").fetchone()[0] == 5


def test_an_engine_killed_during_a_migration_leaves_the_old_library(tmp_path, monkeypatch):
    old_database(tmp_path / "data", 4, monkeypatch)
    code = """import os,sqlite3,sys
from pathlib import Path
from clipvault import storage
class Dies(storage._ClosingConnection):
    def execute(self, sql, *args):
        if 'CREATE TABLE IF NOT EXISTS logs' in sql: os._exit(9)
        return super().execute(sql, *args)
storage._ClosingConnection = Dies
storage.Storage(Path(sys.argv[1]))"""
    source = {**os.environ, "PYTHONPATH": str(Path(organize.__file__).parents[1])}
    assert subprocess.run([sys.executable, "-c", code, str(tmp_path / "data")], env=source).returncode == 9
    with sqlite3.connect(tmp_path / "data" / "clipvault.sqlite3") as db:
        assert db.execute("PRAGMA user_version").fetchone()[0] == 4
    folders = Storage(tmp_path / "data").list_folders()
    assert [(f["name"], f["clip_count"]) for f in folders] == [("favorites", 1), ("Funny", 1)]


def test_a_count_matches_what_the_folder_shows(backend):
    waiting = add_clip(backend.storage, "new.mp4", done=False)
    folder = backend.dispatch("createFolder", {"name": "Mine"})
    backend.dispatch("assignClipToFolder", {"clipId": waiting, "folderId": folder["id"]})
    backend.dispatch("setFavorite", {"clipId": waiting, "favorite": True})
    assert backend.dispatch("listJobs", {})[0]["favorite"] is True
    for row in backend.dispatch("listFolders", {}):
        assert row["clip_count"] == len(backend.dispatch("listClips", {"folderId": row["id"]})) == 0
    job = backend.dispatch("listJobs", {})[0]["id"]
    backend.storage.transition_job(job, JobState.COMPLETE)
    assert [row["clip_count"] for row in backend.dispatch("listFolders", {})] == [1, 1]


def test_folder_names_are_shown_as_typed_or_refused(backend):
    for typed, shown in (("  Best\n of\t2026 ", "Best of 2026"), ("a\x00b", "ab"), ("👨\u200d👩\u200d👧 Clips", "👨\u200d👩\u200d👧 Clips"),
                         ("half \ud83d emoji", "half  emoji"), ("'; DROP TABLE folders;--", "'; DROP TABLE folders;--")):
        assert backend.dispatch("createFolder", {"name": typed})["name"] == shown
    for name in ("", " \n", "\u200b", "\ud800", None):
        with pytest.raises(ValueError, match="cannot be empty"):
            backend.dispatch("createFolder", {"name": name})


def test_undo_ignores_anything_that_is_not_an_automatic_folder(backend):
    for i in range(3):
        add_clip(backend.storage, f"{i}.mp4", "PEAK")
    mine = backend.dispatch("createFolder", {"name": "Mine"})["id"]
    made = [f["id"] for f in backend.dispatch("generateFolders", {})["created"]]
    junk = [1, mine, 999, "abc", None, 1.5, 2**70, *made, *made]
    assert backend.dispatch("removeAutoFolders", {"folderIds": junk}) == {"removed": 1}
    assert backend.dispatch("removeAutoFolders", {}) == {"removed": 0}
    assert names(backend.dispatch("listFolders", {})) == ["Favorites", "Mine"]


@pytest.mark.parametrize("result,title,won", [("match", "Match victory", True), ("match", "Victory", True),
                                              ("round", "Round won", False), ("round", "Victory", False)])
def test_a_stated_result_decides_a_win(result, title, won):
    for game in ("Valorant", "Overwatch"):
        assert organize.match_won(event("victory", scope="match", title=title, result=result), game) is won
        assert not organize.match_won(event("defeat", scope="match", title="Match defeat", result=result), game)


def test_favorites_survive_reindexing_and_a_moved_file(backend, tmp_path):
    storage = backend.storage
    clip = add_clip(storage, "a.mp4", "Valorant")
    other = add_clip(storage, "b.mp4", "Valorant")
    favorites = backend.dispatch("listFolders", {})[0]
    assert (favorites["name"], favorites["kind"], favorites["group"]) == ("Favorites", "favorites", "mine")
    assert backend.dispatch("setFavorite", {"clipId": clip, "favorite": True}) == {"clipId": clip, "favorite": True}
    backend.dispatch("setFavorite", {"clipId": clip, "favorite": True})

    moved = tmp_path / "elsewhere" / "renamed.mp4"
    moved.parent.mkdir()
    (tmp_path / "a.mp4").rename(moved)
    assert storage.discover_clip(moved, "print-a.mp4")[0] == clip
    storage.complete_clip(clip, {"game": "Valorant", "highlights": {
        "title": "New", "events": [], "map_name": "", "recorded_at": ""}}, [1.0])

    assert {row["id"]: row["favorite"] for row in backend.dispatch("listClips", {})} == {clip: True, other: False}
    assert backend.dispatch("getClip", {"clipId": clip})["favorite"] is True
    assert [row["id"] for row in backend.dispatch("listClips", {"folderId": favorites["id"]})] == [clip]
    assert backend.dispatch("listFolders", {})[0]["clip_count"] == 1
    for method in ("search", "searchWithStatus"):
        found = backend.dispatch(method, {"query": "Valorant"})
        rows = found["clips"] if method == "searchWithStatus" else found
        assert {row["id"]: row["favorite"] for row in rows} == {clip: True, other: False}

    # The folder methods an older app uses do the same thing.
    backend.dispatch("removeClipFromFolder", {"clipId": clip, "folderId": favorites["id"]})
    assert backend.dispatch("getClip", {"clipId": clip})["favorite"] is False
    backend.dispatch("assignClipToFolder", {"clipId": other, "folderId": favorites["id"]})
    assert backend.dispatch("getClip", {"clipId": other})["favorite"] is True
    backend.dispatch("setFavorite", {"clipId": other, "favorite": False})
    assert backend.dispatch("listFolders", {})[0]["clip_count"] == 0
    with pytest.raises(KeyError):
        backend.dispatch("setFavorite", {"clipId": 999, "favorite": True})
    with pytest.raises(ValueError, match="cannot be deleted"):
        backend.dispatch("deleteFolder", {"folderId": favorites["id"]})


def test_folder_icon_and_color(backend):
    folder = backend.dispatch("createFolder", {"name": " Best ", "icon": "flag.checkered", "color": "sky"})
    assert {k: folder[k] for k in ("name", "icon", "color", "kind", "group", "clip_count")} == {
        "name": "Best", "icon": "flag.checkered", "color": "sky", "kind": "manual", "group": "mine", "clip_count": 0}
    changed = backend.dispatch("updateFolder", {"folderId": folder["id"], "color": ""})
    assert (changed["name"], changed["icon"], changed["color"]) == ("Best", "flag.checkered", "")
    assert backend.dispatch("updateFolder", {"folderId": folder["id"], "name": "Top", "icon": "star"})["name"] == "Top"
    plain = backend.dispatch("createFolder", {"name": "Old app"})
    assert (plain["icon"], plain["color"]) == ("folder", "")
    assert backend.dispatch("renameFolder", {"folderId": plain["id"], "name": "Renamed"})["name"] == "Renamed"
    for bad in ({"icon": "Star!"}, {"icon": "a" * 61}, {"color": "red"}, {"name": " "}, {"name": "Top"}):
        with pytest.raises(ValueError):
            backend.dispatch("updateFolder", {"folderId": plain["id"], **bad})
    with pytest.raises(KeyError):
        backend.dispatch("updateFolder", {"folderId": 999, "name": "x"})
    assert "rule" not in plain


def library(storage):
    kills = [event("kill", t) for t in (1, 5, 11)]
    for i in range(3):
        add_clip(storage, f"v{i}.mp4", "Valorant", kills if i < 2 else [event("ace", scope="match", owner="teammate")])
        add_clip(storage, f"f{i}.mp4", "Fortnite", [event("victory", scope="match")] if i < 2 else [])
        add_clip(storage, f"u{i}.mp4", "Unknown")
        add_clip(storage, f"q{i}.mp4", "Minecraft", done=False)
    add_clip(storage, "p.mp4", "PEAK", [event("clutch")])


def test_generated_folders_are_complete_and_never_duplicated(backend):
    storage = backend.storage
    library(storage)
    manual = backend.dispatch("createFolder", {"name": "Wins", "icon": "crown", "color": "pink"})
    first = backend.dispatch("generateFolders", {})
    assert [(f["name"], f["group"], f["icon"], f["color"], f["clip_count"]) for f in first["created"]] == [
        ("Fortnite", "games", "figure.fall", "mint", 3), ("Valorant", "games", "scope", "violet", 3),
        ("Wins (auto)", "moments", "trophy", "amber", 2), ("Multikills", "moments", "bolt", "coral", 2)]
    assert all(f["kind"] == "auto" for f in first["created"])
    assert next(f for f in first["folders"] if f["id"] == manual["id"]) == manual
    assert first["folders"] == backend.dispatch("listFolders", {})
    assert first["folders"][0]["kind"] == "favorites"

    # A renamed folder still counts as present, and new clips join by themselves.
    valorant = first["created"][1]["id"]
    backend.dispatch("renameFolder", {"folderId": valorant, "name": "Val"})
    assert backend.dispatch("generateFolders", {})["created"] == []
    new = add_clip(storage, "v9.mp4", "Valorant")
    clips = backend.dispatch("listClips", {"folderId": valorant})
    assert len(clips) == 4 and new in {clip["id"] for clip in clips}
    assert next(f for f in backend.dispatch("listFolders", {}) if f["id"] == valorant)["clip_count"] == 4
    assert len(backend.dispatch("listClips", {"folderId": valorant, "limit": 3, "offset": 3})) == 1

    for method in ("assignClipToFolder", "removeClipFromFolder"):
        with pytest.raises(ValueError, match="fills itself"):
            backend.dispatch(method, {"clipId": new, "folderId": valorant})

    # Undo removes only generated folders, and the next press brings them back once.
    ids = [f["id"] for f in first["folders"]] + [999]
    assert backend.dispatch("removeAutoFolders", {"folderIds": ids}) == {"removed": 4}
    assert names(backend.dispatch("listFolders", {})) == ["Favorites", "Wins"]
    assert len(backend.dispatch("generateFolders", {})["created"]) == 4
    assert backend.dispatch("generateFolders", {})["created"] == []


def test_neighbouring_game_folders_have_different_colors(backend):
    for game in range(12):
        for i in range(3):
            add_clip(backend.storage, f"{game}-{i}.mp4", f"Game Number {game}")
    colors = [f["color"] for f in backend.dispatch("generateFolders", {})["created"]]
    assert len(colors) == 12 and set(colors) == set(organize.GAME_COLORS)
    assert all(a != b for a, b in zip(colors, colors[1:]))


@pytest.mark.parametrize("game,icon", [
    ("Valorant", "scope"), ("Overwatch 2", "scope"), ("Fortnite", "figure.fall"), ("PUBG", "figure.fall"),
    ("Forza Horizon 5", "car.side"), ("Minecraft", "cube"), ("DayZ", "cube"), ("Among Us", "person.3"),
    ("Geometry Dash", "gamecontroller"), ("Roblox", "gamecontroller"), ("Something New", "gamecontroller")])
def test_game_icons(game, icon):
    assert organize.game_icon(game) == icon


@pytest.mark.parametrize("game,value,won", [
    # Facts stored before match and round results were told apart.
    ("Fortnite", event("victory", scope="match"), True),
    ("Marvel Rivals", event("victory", scope="match"), True),
    ("Valorant", event("victory", scope="match"), False),
    ("Counter-Strike 2", event("victory", scope="match"), False),
    ("Forza Horizon 5", event("first place"), True),
    ("Forza Horizon 5", event("finish"), False),
    ("Fortnite", event("defeat", scope="match"), False),
    # Facts that name the level, in whichever field they use.
    ("Valorant", {"type": "victory", "kind": "round won", "scope": "match", "title": "Round won"}, False),
    ("Marvel Rivals", {"type": "victory", "kind": "victory", "scope": "round", "title": "Victory"}, False),
    ("Valorant", {"type": "round won", "title": "Round won"}, False),
    ("Valorant", {"type": "victory", "kind": "victory", "scope": "match", "title": "Match won"}, True),
    ("Valorant", {"type": "match won"}, True),
    ("Valorant", {"type": "victory", "label": "match result", "title": "Victory"}, True),
    ("Valorant", {"type": "defeat", "title": "Match lost"}, False),
    ("Overwatch 2", {"type": "victory", "owner": "enemy"}, False),
    ("Valorant", {}, False), ("Valorant", {"type": None, "title": 3}, False),
])
def test_only_a_won_match_counts_as_a_win(game, value, won):
    assert organize.match_won(value, game) is won


def test_moments_must_be_yours():
    def moments(*events):
        return organize.rules("Valorant", events) - {"game:valorant"}
    assert moments(event("ace"), event("clutch", scope="match", owner="you")) == {"moment:aces"}
    assert not moments(event("ace", scope="match"), event("clutch", owner="enemy"), event("team ace"))
    assert not moments(event("triple kill", scope="match"))
    assert moments(event("triple kill")) == {"moment:multikills"}
    assert moments(*(event("kill", t) for t in (20, 1, 11, 9))) == {"moment:multikills"}
    assert not moments(*(event("kill", t) for t in (1, 6, 11.5)))
    assert not moments(*(event("kill", t, scope="match") for t in (1, 2, 3)))
    assert organize.rules("Unknown", [None, "x", {}]) == set() == organize.rules("", None)


def described(game, samples, name=""):
    """Facts as the screen reader publishes them, from what each half second showed."""
    rows = [{"time": i/2, "text": [], **sample} for i, sample in enumerate(samples)]
    facts = hud.corroborate(dict(hud.analyze(rows, game), raw=hud.pack(rows)), [], 3)
    return hud.describe({}, game, {"map": name} if name else {}, facts, len(rows) / 2)["highlights"]


def lines(*texts, hold=4):
    return [{"text": [text] if text else []} for text in texts for _ in range(hold)]


@pytest.mark.parametrize("game,banner,title,won", [
    ("Valorant", "VICTORY", "Match victory", True), ("Valorant", "WON", "Round won", False),
    ("Valorant", "DEFEAT", "Match defeat", False), ("Valorant", "LOST", "Round lost", False),
    ("Fortnite", "VICTORY ROYALE", "Victory Royale", True), ("Overwatch", "VICTORY", "Victory", True),
    ("Marvel Rivals", "DEFEAT", "Defeat", False)])
def test_results_read_on_screen_fill_the_wins_folder(game, banner, title, won):
    events = described(game, lines("", "", banner, "", ""))["events"]
    assert [e["title"] for e in events] == [title]
    assert ("moment:wins" in organize.rules(game, events)) is won


def test_kills_at_the_same_time_count_one_by_one():
    one, two = "you eliminated RIVALONE", "you eliminated SOMEBODY"
    both = described("Fortnite", [{}, {}, {"text": [one, two]}, {"text": [one, two]}, *lines("", ""), *lines(
        "you eliminated THIRDFOE", hold=2), {}, {}])["events"]
    assert [(e["type"], e["start"]) for e in both] == [("kill", 1.0), ("kill", 1.0), ("kill", 6.0)]
    assert "moment:multikills" in organize.rules("Fortnite", both)
    assert "moment:multikills" not in organize.rules("Fortnite", both[1:])
