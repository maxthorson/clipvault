# Game context

The desktop build ships a local vocabulary, classifier coefficients and numeric
minimap features. It requires no online lookups or hosted inference. Nothing in it
was learned from anyone's library. The one exception is the shape of ten digits in
Valorant's fixed font, averaged from checked frames. They read every clip the same way.

A clip in the first library and a clip added a year later must turn out the same. So
no rule may depend on which clips someone already has, and no weights may be fitted
to a private collection. Tests use drawn pictures. A private clip can show that a rule
is wrong, but the new rule must follow from how the game works, for every player.

## Data and rebuild

- [Valorant-API maps](https://valorant-api.com/v1/maps) provides English names,
  callouts and icon references. [Riot's directory](https://playvalorant.com/en-us/maps/)
  provides standard map context. The snapshot includes 16 maps with callouts.
  Unnamed regions and spawn labels alone are insufficient for identification.
- [OverFast](https://overfast-api.tekrop.fr/maps) supplies Overwatch map names,
  locations and supported modes. The mode must appear in the clip.
- [Marvel Rivals](https://www.marvelrivals.com/?part=maps) supplies maps and
  settings. Objective associations use the additional references in places.json.
- [Fortnite-API](https://fortnite-api.com/v1/map) and a historical name list
  provide location candidates. Epic's island pages verify five Creative code
  mappings. Unknown repeated island codes remain searchable.
- [PrismarineJS](https://github.com/PrismarineJS/minecraft-data/blob/master/data/pc/1.21.4/biomes.json)
  supplies Minecraft biome names. A visible biome label is required.
  [Forza](https://forza.net/news/forza-horizon-6-features) supplies selected
  Horizon 6 landmark names. The existing Counter-Strike list remains available.

The exact reference URLs are in src/clipvault/places.json. This is a local
development snapshot. Check attribution, permissions and data freshness before
public redistribution. No map artwork is embedded in the app.

Run `python tools/train_map_context.py` to reproduce the small ridge classifier.
It learns from 512 simulated partial observations per map, with random omissions
and false sightings. Noisy text repairs require an independent repeated exact
match in the same clip. Tied sets of matching maps stay unresolved without
additional evidence.

For each map under callouts, obtain the matching displayIcon from the map
endpoint as `<displayName>.png` in a local reference directory. Run
`PYTHONPATH=src python tools/train_minimap.py path/to/references`. This extracts
SIFT descriptors at two scales. At runtime, nearest-neighbor matching and
geometric verification require distributed matching points and at least two
agreeing frames. Conflicts leave the map empty with possible alternatives.
A recognized capture map has priority. Changes to references require a HUD
checkpoint version bump and refreshed metadata.

## Game identification

`games.py` compares the label with the picture. It holds no weights and treats every
game alike. `game_names.TITLES` lists widely played games from general knowledge. The
list tells a title from other words, and a game that is not on it can still be named.

- The recorder writes the filename, so the two together count as one label.
- The vision model takes one look at a labelled clip. If it sees the same game or
  nothing certain, the label stands.
- If it sees another game, it takes two more looks. Two must agree with none against,
  and text on screen must belong to that game alone. Otherwise the label stands.
- If the recorder and the filename disagree, the picture decides between them.

A clip with no label needs two pieces of evidence. One answer
from the vision model is never enough. These pairs can name it:

- Two looks at different frames that agree, with fewer than two looks against.
- One look and text on screen that only this game prints, or its title alone on
  a line. Text that points to another game blocks the answer.
- One look and the same title in the file name or the two folders above it.
- Answers about the parts of the clip. Three must agree, or two with text on
  screen or when the clip has only two parts. They need a third of all parts
  and three times the answers for other games.

`game_names.py` turns an answer into one title first. It removes editions and
marks, merges other spellings and drops genres, desktop apps and hedged answers.
Different games of a series together name only the series. Its list of phrases
comes from general knowledge, not from checked footage, so a phrase supports an
answer and never names a game alone.

Blank frames and a picture that stands still are skipped. Only a clip that would
stay Unknown costs more: Tesseract reads up to six large frames, then the model
gets up to three more looks at two larger frames each. A desktop or web page
gets no more looks. A model that gives the same wrong answer twice is still believed.

Aspect ratio, black bars and windowed capture do not matter to these rules.

## The player's kills and deaths

`player_events.py` reads the games below from their own feeds and notices. Rows
are found by color at any height, and in several HUD sizes and video sizes.

| Game | What marks the player | Extra proof |
| --- | --- | --- |
| Valorant | Yellow outline on the player's side of a row | The kill medal, or a lasting clear row while no teammate is watched. A faint row needs a lasting medal of its own |
| Counter-Strike 2 | Own kill: dark row in a red frame. Own death: dark red row | Nothing counts after the player's death until a new round, because a watched teammate may get the same frame |
| Marvel Rivals | White row, ally name first | The row lasts |
| Marvel Rivals result | Large slanted VICTORY or DEFEAT banner. This is a match event | The vision model reads the same result |
| Overwatch, Fortnite, Minecraft | Their own notices, health bar and death screen | See the code |

`notices.py` covers other games: a kill counts once per named victim, and words
such as WASTED or DEAD mean a death only in the game that prints them. Quoted
speech, subtitles and feed lines about other players don't count.

Recorders such as SteelSeries Moments can save the game's own event marks in the
file. A mark becomes an event if nothing on screen within 3 seconds matches it.
Ambiguous names such as "Eliminated" stay plain bookmarks.

The Counter-Strike rows follow published descriptions of the game's HUD and were
tested on drawn frames only. Nobody has compared them with real footage yet.

## Printed context

`screen.py` crops the few places where a game prints its own context and reads
only those. `places.read` merges the result with the general reader. Values
need repeated agreement and a missing value stays absent.

| Game | Read from the screen | Fact |
| --- | --- | --- |
| Valorant | Round totals beside the timer | Round score |
| Valorant | Shooting range panel | The Range |
| Valorant | Match summary page | Map of the finished match |
| Overwatch | Match introduction title, scoreboard header | Map and mode |
| Overwatch | Objective pill, capture mark, round counters, robot distances | Mode and objective |
| Marvel Rivals | Objective banner, result heading | Map and mode |
| Marvel Rivals | Cancel match button | Matchmaking |
| Fortnite | Island code pill, ready panel title | Island and code |
| Fortnite | Round counter, landmark banner, bus and storm lines | Round, area, Battle Royale |
| Minecraft | Coordinates, days played, biome line, advancement panel | Position, day, dimension, death place, advancement |
| Forza Horizon | Progress and time, zone panel, event introduction, leaderboard | Activity, course, car, race position |
| Marathon, Among Us | Area name | Area, and The Skeld from its own rooms |
| Gamble With Your Friends | Day counter | Day |

Minecraft digits use an exact reader for the bitmap font in `pixelfont.py`.
Valorant totals use ten averaged digit shapes in `score_digits.npz`. Rebuild
them from labeled frames with `python tools/train_score_digits.py labels.csv`.
The file holds numbers only.

Some values are deductions with a narrow basis:

- A captured point beside the payload task means Hybrid. Its steady absence
  means Escort. Attack or defend objective A alone gives no mode.
- A Rivals objective maps to an arena only through the phrases and sources in
  places.json. An arena named by the previous result screen and another named
  by the live objective stay candidates.
- A mode on a Rivals loading screen outranks the queue menu before it. A mode
  word inside a Fortnite island's name is not a mode.
- A Valorant match summary names the map of the finished match. That result keeps
  its own map when the next match in the clip is played elsewhere.
- A dimension follows from the biome names, since each biome generates in one
  dimension. Without a biome line there is no dimension.
- A death place is the last position read within six seconds before the death
  screen.
- A printed heading is not a map when it shares the view with an inventory,
  a container, a menu or a loading screen. There is no general title reader for
  unfamiliar games, because headings on objects and menus outnumbered places.

Raise `places.VERSION` when these readers change. Finished clips then read their
on-screen text again without running vision or transcription.

A search treats a printed value as a strict filter when it is specific. One
ordinary word, such as a room called Storage, filters only when the query names
the game or holds nothing else. If such a match leaves no clip, text search runs.

## Limits

A location is text on screen. It may belong to a spectator, replay, objective
or minimap. Combining locations with events filters by time, not by exact
character position. A failed match does not imply absence. English HUD text,
layout, resolution, occlusion, changing game versions and short clips affect
coverage. Game family support varies. The 86-clip refresh used cached event
and transcript evidence with fresh media probes and targeted region reads.
The reported map counts measure coverage, not accuracy on independently
labeled footage. The large vision model was not fine-tuned.
