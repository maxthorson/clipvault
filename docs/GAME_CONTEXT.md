# Game context

The desktop build ships a local vocabulary, classifier coefficients and numeric
minimap features. It requires no online lookups or hosted inference. No private
recordings went into the map and place models. The game layout weights are
numbers fitted to recordings and contain no frames.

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

`games.py` averages signed edges over 15 frames. Moving scenery cancels and the
HUD stays. A linear model scores the whole clip and each third. A game gets a
vote only above its own threshold, when at least two thirds agree. A game also
needs two recording sessions and must be recognized in most held-out clips.
Other games stay in the model as examples of what the voting games are not.

- The recorder writes the filename, so the two together count as one label. A
  label that agrees with the layout, or meets no layout vote, is accepted.
- A layout vote names a generic capture without using the vision model.
- When a layout contradicts the label, the vision model looks at up to three
  frame groups. Two must support a side. Otherwise a game the model knows
  becomes Unknown and an unfamiliar game keeps its label.

Rebuild with `PYTHONPATH=src python tools/train_game_layouts.py manifest.csv`.
The private manifest lists frame folders, checked games and recording sessions.
Keep holdout clips out of it. The tool tests each clip without its session, then
removes whole games to measure votes on unknown ones. Bump `games.VERSION` after
a rebuild. Layouts shift with aspect ratio, black bars and windowed capture, so
the vote usually abstains there. The Forza Horizon edition comes from the label.

## Limits

A location is text on screen. It may belong to a spectator, replay, objective
or minimap. Combining locations with events filters by time, not by exact
character position. A failed match does not imply absence. English HUD text,
layout, resolution, occlusion, changing game versions and short clips affect
coverage. Game family support varies. The 86-clip refresh used cached event
and transcript evidence with fresh media probes and targeted region reads.
The reported map counts measure coverage, not accuracy on independently
labeled footage. The large vision model was not fine-tuned.
