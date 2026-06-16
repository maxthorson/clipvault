"""
game_knowledge.py
Game-specific knowledge injected into LLaVA prompts for richer analysis.
"""

import re
from datetime import datetime

# ── Filename parsing ──────────────────────────────────────────────────────────

GAME_NAME_MAP = {

    # ── Riot Games ────────────────────────────────────────────────────────────
    "valorant":              "Valorant",
        "valo":                  "Valorant",
    "legendsofruneterra":    "Legends of Runeterra",
    "lor":                   "Legends of Runeterra",
    "teamfighttactics":      "Teamfight Tactics",
    "tft":                   "Teamfight Tactics",

    # ── Shooter / Hero Shooter ────────────────────────────────────────────────
    "marvelrivals":          "Marvel Rivals",
    "marvelrival":           "Marvel Rivals",
    "rivals":                "Marvel Rivals",
    "overwatch":             "Overwatch 2",
    "overwatch2":            "Overwatch 2",
    "ow2":                   "Overwatch 2",
    "apex":                  "Apex Legends",
    "apexlegends":           "Apex Legends",
    "fortnite":              "Fortnite",
    "pubg":                  "PUBG",
    "battlegrounds":         "PUBG",
    "warzone":               "Call of Duty: Warzone",
    "callofduty":            "Call of Duty",
    "cod":                   "Call of Duty",
    "modernwarfare":         "Call of Duty: Modern Warfare",
    "mw2":                   "Call of Duty: Modern Warfare 2",
    "mw3":                   "Call of Duty: Modern Warfare 3",
    "blackops":              "Call of Duty: Black Ops",
    "csgo":                  "CS:GO",
    "cs2":                   "CS2",
    "counterstrike":         "CS2",
    "rainbowsix":            "Rainbow Six Siege",
    "r6siege":               "Rainbow Six Siege",
    "r6":                    "Rainbow Six Siege",
    "siege":                 "Rainbow Six Siege",
    "battlefield":           "Battlefield",
    "battlefield1":          "Battlefield 1",
    "battlefield4":          "Battlefield 4",
    "battlefield5":          "Battlefield 5",
    "battlefieldv":          "Battlefield V",
    "battlefield2042":       "Battlefield 2042",
    "halo":                  "Halo",
    "haloinfinite":          "Halo Infinite",
    "halomcc":               "Halo: MCC",
    "titanfall":             "Titanfall 2",
    "titanfall2":            "Titanfall 2",
    "splitgate":             "Splitgate",
    "splitgate2":            "Splitgate 2",
    "destiny":               "Destiny 2",
    "destiny2":              "Destiny 2",
    "thefinals":             "The Finals",
    "xdefiant":              "XDefiant",
    "tarisland":             "Tarisland",
        "diabloiv":              "Diablo IV",
    "diabloimmoral":         "Diablo Immortal",
        "huntshowdown":          "Hunt: Showdown",
    "paladins":              "Paladins",
    "battlebit":             "BattleBit Remastered",
    "ironsight":             "Ironsight",
    "toxikk":                "TOXIKK",
    "quake":                 "Quake",
    "quakechampions":        "Quake Champions",
    "superhot":              "Superhot",
    "contractorsvr":         "Contractors VR",
    "pavlov":                "Pavlov",
    "onward":                "Onward",

    # ── Battle Royale ─────────────────────────────────────────────────────────
    "fallguys":              "Fall Guys",
    "fallguy":               "Fall Guys",
    "naraka":                "Naraka: Bladepoint",
    "narakabladepoint":      "Naraka: Bladepoint",
    "spellbreak":            "Spellbreak",
    "hyperscape":            "Hyper Scape",
    "surviv":                "Surviv.io",
    "codenamecure":          "Codename Cure",

    # ── MOBA ──────────────────────────────────────────────────────────────────
    "leagueoflegends":       "League of Legends",
    "lol":                   "League of Legends",
        "dota2":                 "Dota 2",
    "smite":                 "SMITE",
    "smite2":                "SMITE 2",
    "hots":                  "Heroes of the Storm",
    "heroesofthestorm":      "Heroes of the Storm",
    "mobilelegends":         "Mobile Legends",
    "mlbb":                  "Mobile Legends",
    "wildrif":               "Wild Rift",
    "wildrift":              "Wild Rift",
    "honorofkings":          "Honor of Kings",
    "battlerite":            "Battlerite",
    "deadlock":              "Deadlock",

    # ── Minecraft & Variants ─────────────────────────────────────────────────
    "minecraft":             "Minecraft",
        "minecraftdungeons":     "Minecraft Dungeons",
    "minecraftlegends":      "Minecraft Legends",

    # ── Sandbox / Survival / Crafting ────────────────────────────────────────
    "astroneer":             "Astroneer",
    "subnautica":            "Subnautica",
    "subnauticabelowzero":   "Subnautica: Below Zero",
    "theforest":             "The Forest",
    "sonsoftheforest":       "Sons of The Forest",
    "sonsofforest":          "Sons of The Forest",
    "terraria":              "Terraria",
    "stardewvalley":         "Stardew Valley",
    "stardew":               "Stardew Valley",
    "valheim":               "Valheim",
    "7daystodie":            "7 Days to Die",
    "7days":                 "7 Days to Die",
            "arksurvival":           "ARK: Survival Evolved",
    "arksurvivalevolved":    "ARK: Survival Evolved",
    "arksurvivalascended":   "ARK: Survival Ascended",
    "grounded":              "Grounded",
    "nomanssky":             "No Man's Sky",
    "nms":                   "No Man's Sky",
    "satisfactory":          "Satisfactory",
    "factorio":              "Factorio",
    "dsp":                   "Dyson Sphere Program",
    "dysonsphereprog":       "Dyson Sphere Program",
    "rimworld":              "RimWorld",
    "dwarf":                 "Dwarf Fortress",
    "dwarffortress":         "Dwarf Fortress",
    "timberborn":            "Timberborn",
    "planetcrafter":         "The Planet Crafter",
    "theplanetcrafter":      "The Planet Crafter",
            "strandeddeep":          "Stranded Deep",
        "greenh":                "Green Hell",
    "greenhell":             "Green Hell",
    "theisle":               "The Isle",
    "isle":                  "The Isle",
    "path of titans":        "Path of Titans",
    "pathoftitans":          "Path of Titans",
    "enshrouded":            "Enshrouded",
    "palworld":              "Palworld",
    "craftopia":             "Craftopia",
    "conan":                 "Conan Exiles",
    "conanexiles":           "Conan Exiles",
    "dayz":                  "DayZ",
    "scum":                  "SCUM",
    "mordhau":               "Mordhau",
    "chivalry":              "Chivalry 2",
    "chivalry2":             "Chivalry 2",
        "medievaldynasty":       "Medieval Dynasty",
    "kingdomcome":           "Kingdom Come: Deliverance",
    "kcd":                   "Kingdom Come: Deliverance",
    "kcd2":                  "Kingdom Come: Deliverance II",
    "icarus":                "Icarus",
    "vrising":               "V Rising",
        "miscreated":            "Miscreated",
    "empyrion":              "Empyrion",
    "startrek":              "Star Trek Online",
    "startrekonline":        "Star Trek Online",
    "nw":                    "New World",
    "newworld":              "New World",
    
    # ── RPG ───────────────────────────────────────────────────────────────────
    "eldenring":             "Elden Ring",
    "darksouls":             "Dark Souls",
    "darksouls2":            "Dark Souls II",
    "darksouls3":            "Dark Souls III",
    "ds3":                   "Dark Souls III",
    "ds1":                   "Dark Souls",
    "bloodborne":            "Bloodborne",
    "sekiro":                "Sekiro: Shadows Die Twice",
    "deathstranding":        "Death Stranding",
    "skyrim":                "Skyrim",
    "oblivion":              "Oblivion",
    "morrowind":             "Morrowind",
    "cyberpunk":             "Cyberpunk 2077",
    "cyberpunk2077":         "Cyberpunk 2077",
    "witcher":               "The Witcher",
    "witcher3":              "The Witcher 3",
    "thewitcher3":           "The Witcher 3",
    "baldursgate":           "Baldur's Gate 3",
    "baldursgate3":          "Baldur's Gate 3",
    "bg3":                   "Baldur's Gate 3",
    "diablo":                "Diablo",
    "diablo4":               "Diablo IV",
    "diabloiv":              "Diablo IV",
    "pathofexile":           "Path of Exile",
    "poe":                   "Path of Exile",
    "poe2":                  "Path of Exile 2",
    "pathofexile2":          "Path of Exile 2",
    "monsterhunter":         "Monster Hunter",
    "monsterhunterworld":    "Monster Hunter: World",
    "mhworld":               "Monster Hunter: World",
    "mhrise":                "Monster Hunter Rise",
    "monsterhunterrise":     "Monster Hunter Rise",
    "mhwilds":               "Monster Hunter Wilds",
    "monsterhunterwilds":    "Monster Hunter Wilds",
    "finalfantasy":          "Final Fantasy",
    "ffxiv":                 "Final Fantasy XIV",
    "ff14":                  "Final Fantasy XIV",
    "ff16":                  "Final Fantasy XVI",
    "ff7":                   "Final Fantasy VII",
    "ff7remake":             "Final Fantasy VII Remake",
    "dragonage":             "Dragon Age",
    "dragonageinquisition":  "Dragon Age: Inquisition",
    "dragonageveilguard":    "Dragon Age: The Veilguard",
    "masseffect":            "Mass Effect",
    "starfield":             "Starfield",
    "fallout":               "Fallout",
    "fallout4":              "Fallout 4",
    "fallout76":             "Fallout 76",
    "fo76":                  "Fallout 76",
    "nioh":                  "Nioh",
    "nioh2":                 "Nioh 2",
    "wo":                    "Wo Long: Fallen Dynasty",
    "wolong":                "Wo Long: Fallen Dynasty",
    "lies":                  "Lies of P",
    "liesofp":               "Lies of P",
    "remnant":               "Remnant 2",
    "remnant2":              "Remnant 2",
    "outward":               "Outward",
    "torchlight":            "Torchlight",
    "noita":                 "Noita",
    "deepwoken":             "Deepwoken",
    "worldofwarcraft":       "World of Warcraft",
    "wow":                   "World of Warcraft",
    "wowclassic":            "WoW Classic",
    "guildwars":             "Guild Wars 2",
    "guildwars2":            "Guild Wars 2",
    "gw2":                   "Guild Wars 2",
    "runescape":             "RuneScape",
    "rs3":                   "RuneScape",
    "osrs":                  "Old School RuneScape",
    "oldschoolrunescape":    "Old School RuneScape",
    "neverwinter":           "Neverwinter",
    "swtor":                 "Star Wars: The Old Republic",
    "starwarsoldrepublic":   "Star Wars: The Old Republic",
    "elderscrollsonline":    "Elder Scrolls Online",
    "eso":                   "Elder Scrolls Online",
    "lotro":                 "Lord of the Rings Online",

    # ── Platformer / Indie ────────────────────────────────────────────────────
    "hollowknight":          "Hollow Knight",
    "silksong":              "Hollow Knight: Silksong",
    "celeste":               "Celeste",
    "cuphead":               "Cuphead",
    "hades":                 "Hades",
    "hades2":                "Hades II",
    "returnal":              "Returnal",
        "deadcells":             "Dead Cells",
    "riskofrain":            "Risk of Rain 2",
    "riskofrain2":           "Risk of Rain 2",
    "ror2":                  "Risk of Rain 2",
        "slaythespire":          "Slay the Spire",
    "sts":                   "Slay the Spire",
    "inscryption":           "Inscryption",
        "enterthegungeon":       "Enter the Gungeon",
    "gungeon":               "Enter the Gungeon",
        "bindingofisaac":        "The Binding of Isaac",
    "isaac":                 "The Binding of Isaac",
    "spelunky":              "Spelunky",
    "spelunky2":             "Spelunky 2",
    "shovelknight":          "Shovel Knight",
    "ori":                   "Ori",
    "oriandtheblindforest":  "Ori and the Blind Forest",
    "metroid":               "Metroid",
    "metroiddread":          "Metroid Dread",
    "castlevania":           "Castlevania",
    "axion":                 "Axiom Verge",
    "axiomverge":            "Axiom Verge",
    "tunic":                 "Tunic",
    "salt":                  "Salt and Sanctuary",
    "saltandsanctuary":      "Salt and Sanctuary",
    "blasphemous":           "Blasphemous",
    "blasphemous2":          "Blasphemous II",
        "enderlilies":           "Ender Lilies",
    "silenthill":            "Silent Hill",
    "silenthill2":           "Silent Hill 2",
    "residentevil":          "Resident Evil",
    "re4":                   "Resident Evil 4",
    "re8":                   "Resident Evil Village",
    "revillage":             "Resident Evil Village",
    "re2":                   "Resident Evil 2",
    "re3":                   "Resident Evil 3",
    "re4remake":             "Resident Evil 4 Remake",

    # ── Action / Hack and Slash ───────────────────────────────────────────────
    "sifu":                  "Sifu",
    "ghostoftsushima":       "Ghost of Tsushima",
        "ghostrunner":           "Ghostrunner",
    "ghostrunner2":          "Ghostrunner 2",
    "devilmaycry":           "Devil May Cry",
    "dmc":                   "Devil May Cry",
    "dmc5":                  "Devil May Cry 5",
    "bayonetta":             "Bayonetta",
    "bayonetta3":            "Bayonetta 3",
    "nierseries":            "NieR",
    "nierautomata":          "NieR: Automata",
    "nier":                  "NieR: Automata",
    "hificrush":             "Hi-Fi RUSH",
    "hifirush":              "Hi-Fi RUSH",
    "spiderman":             "Marvel's Spider-Man",
    "spiderman2":            "Marvel's Spider-Man 2",
    "wolverine":             "Marvel's Wolverine",
    "gotham":                "Gotham Knights",
    "gothamknights":         "Gotham Knights",
    "arkhamnknight":         "Batman: Arkham Knight",
    "batman":                "Batman: Arkham",
    "godofwar":              "God of War",
    "godofwaragnarok":       "God of War: Ragnarök",
    "gow":                   "God of War",
    "gowragnarok":           "God of War: Ragnarök",
    "assassinscreed":        "Assassin's Creed",
        "acvalhalla":            "Assassin's Creed Valhalla",
    "acorigins":             "Assassin's Creed Origins",
    "acodyssey":             "Assassin's Creed Odyssey",
    "acmirage":              "Assassin's Creed Mirage",
    "acshadows":             "Assassin's Creed Shadows",

    # ── Open World / Adventure ────────────────────────────────────────────────
    "gta":                   "GTA V",
        "grandtheftauto":        "GTA V",
    "grandtheftautov":       "GTA V",
    "gta6":                  "GTA VI",
    "gtavi":                 "GTA VI",
    "reddeadredemption":     "Red Dead Redemption 2",
    "rdr":                   "Red Dead Redemption",
    "rdr2":                  "Red Dead Redemption 2",
    "reddead2":              "Red Dead Redemption 2",
    "seaofthieves":          "Sea of Thieves",
    "seaoftheives":          "Sea of Thieves",
    "zelda":                 "The Legend of Zelda",
    "zeldabreathofthewild":  "Zelda: Breath of the Wild",
    "botw":                  "Zelda: Breath of the Wild",
    "totk":                  "Zelda: Tears of the Kingdom",
    "zeldatearsofthekingdom":"Zelda: Tears of the Kingdom",
    "pokemon":               "Pokémon",
    "pokemonsv":             "Pokémon Scarlet/Violet",
    "mariokart":             "Mario Kart",
    "supermario":            "Super Mario",
    "supermarioodyssey":     "Super Mario Odyssey",
    "mariorpg":              "Super Mario RPG",
    "cyberpunkphantomlib":   "Cyberpunk 2077: Phantom Liberty",
    "horizonzerodawn":       "Horizon Zero Dawn",
    "horizonforbiddenwest":  "Horizon Forbidden West",
        "spidermanmilemorales":  "Spider-Man: Miles Morales",
    "thelastofus":           "The Last of Us",
    "tlou":                  "The Last of Us",
    "tlou2":                 "The Last of Us Part II",
    "uncharted":             "Uncharted",
    "uncharted4":            "Uncharted 4",
        "alanthewake":           "Alan Wake",
    "alanwake":              "Alan Wake 2",
    "alanwake2":             "Alan Wake 2",
    "deathloop":             "Deathloop",
        "outriders":             "Outriders",
    "tinytinaswonderlands":  "Tiny Tina's Wonderlands",
    "wonderlands":           "Tiny Tina's Wonderlands",
    "borderlands":           "Borderlands",
    "borderlands3":          "Borderlands 3",

    # ── Horror ────────────────────────────────────────────────────────────────
    "phasmophobia":          "Phasmophobia",
    "phasmo":                "Phasmophobia",
    "lethalcompany":         "Lethal Company",
    "deadbydaylight":        "Dead by Daylight",
    "dbd":                   "Dead by Daylight",
    "thefox":                "The Fox",
    "labyrinthine":          "Labyrinthine",
    "forewarned":            "Forewarned",
    "devour":                "DEVOUR",
    "visage":                "Visage",
    "outlast":               "Outlast",
    "outlast2":              "Outlast 2",
    "outlasttrials":         "The Outlast Trials",
    "pigsaw":                "Pigsaw",
    "fnaf":                  "Five Nights at Freddy's",
    "fivenightsatfreddys":   "Five Nights at Freddy's",
    "amnesia":               "Amnesia",
    "amnesiathedarkdescent": "Amnesia: The Dark Descent",
    "sumo":                  "Sumo",
    "monsterthemovie":       "Monster",
    "backrooms":             "The Backrooms",
    "poppy":                 "Poppy Playtime",
    "poppyplaytime":         "Poppy Playtime",
    "littlenightmares":      "Little Nightmares",
    "littlenightmares2":     "Little Nightmares 2",
    "signalis":              "SIGNALIS",
    "layers":                "Layers of Fear",
    "layersoffear":          "Layers of Fear",

    # ── Co-op / Social / Party ────────────────────────────────────────────────
    "deeprockgalactic":      "Deep Rock Galactic",
    "drg":                   "Deep Rock Galactic",
    "helldivers":            "Helldivers 2",
    "helldivers2":           "Helldivers 2",
    "warframe":              "Warframe",
    "phasmophobia":          "Phasmophobia",
    "amongus":               "Among Us",
    "amogus":                "Among Us",
        "untitledgoosegame":     "Untitled Goose Game",
    "overcooked":            "Overcooked",
    "overcooked2":           "Overcooked 2",
    "itakes2":               "It Takes Two",
    "ittakestw":             "It Takes Two",
    "ittakestwo":            "It Takes Two",
    "afriend":               "A Way Out",
    "awayout":               "A Way Out",
    "astroneers":            "Astroneer",
    "nomore":                "No More Heroes",
    "plutosphere":           "Plutosphere",
    "jackbox":               "Jackbox",
    "jackboxpartygames":     "Jackbox Party Games",
    "pummel":                "Pummel Party",
    "pummelparty":           "Pummel Party",
    "garticphone":           "Gartic Phone",
    "tabletop":              "Tabletop Simulator",
    "tabletopsimulator":     "Tabletop Simulator",

    # ── Sports / Racing ───────────────────────────────────────────────────────
    "fifas":                 "EA Sports FC",
    "fifa":                  "FIFA",
    "fifa24":                "FIFA 24",
    "easportsfc":            "EA Sports FC",
    "fc24":                  "EA Sports FC 24",
    "fc25":                  "EA Sports FC 25",
    "pes":                   "eFootball",
    "efootball":             "eFootball",
    "nba2k":                 "NBA 2K",
    "nba2k25":               "NBA 2K25",
    "nba2k24":               "NBA 2K24",
    "madden":                "Madden NFL",
    "madden25":              "Madden 25",
        "nhl25":                 "NHL 25",
    "forza":                 "Forza",
    "forzamotorsport":       "Forza Motorsport",
    "forzahorizon":          "Forza Horizon",
    "forzahorizon5":         "Forza Horizon 5",
        "f124":                  "F1 24",
    "f125":                  "F1 25",
    "granturismo":           "Gran Turismo 7",
    "gt7":                   "Gran Turismo 7",
    "needforspeed":          "Need for Speed",
    "nfs":                   "Need for Speed",
    "wreckfest":             "Wreckfest",
    "beamng":                "BeamNG.drive",
    "beamngdrive":           "BeamNG.drive",
    "assettocorsa":          "Assetto Corsa",
    "ac2":                   "Assetto Corsa Evo",
    "iracing":               "iRacing",
    "dirtral":               "DiRT Rally",
    "dirtrally":             "DiRT Rally",
    "ea sports wrc":         "EA Sports WRC",
    "wrc":                   "EA Sports WRC",
    "rocketleague":          "Rocket League",
            "ea sports pga":         "EA Sports PGA Tour",
    "pgat":                  "PGA Tour 2K",

    # ── Strategy / Simulation ─────────────────────────────────────────────────
    "civilization":          "Civilization VI",
    "civ6":                  "Civilization VI",
    "civ7":                  "Civilization VII",
    "totalwar":              "Total War",
    "totalwarwarhammer":     "Total War: Warhammer",
    "starcraft":             "StarCraft II",
    "starcraft2":            "StarCraft II",
    "sc2":                   "StarCraft II",
    "ageofempires":          "Age of Empires",
    "aoe4":                  "Age of Empires IV",
    "eu4":                   "Europa Universalis IV",
    "ck3":                   "Crusader Kings III",
    "hoi4":                  "Hearts of Iron IV",
    "stellaris":             "Stellaris",
    "victoria3":             "Victoria 3",
    "xcom":                  "XCOM",
    "xcom2":                 "XCOM 2",
    "frostpunk":             "Frostpunk",
    "frostpunk2":            "Frostpunk 2",
    "thesilent":             "Against the Storm",
    "againstthestorm":       "Against the Storm",
    "humankind":             "Humankind",
    "planetcoaster":         "Planet Coaster",
    "planetcoaster2":        "Planet Coaster 2",
    "planetzoo":             "Planet Zoo",
    "cityskylines":          "Cities: Skylines",
    "cityskylines2":         "Cities: Skylines II",
    "surviving":             "Surviving Mars",
    "survivingmars":         "Surviving Mars",
    "tropico":               "Tropico",
    "tropico6":              "Tropico 6",
    "anno":                  "Anno",
    "anno1800":              "Anno 1800",
    "simcity":               "SimCity",
    "themeparkworld":        "Theme Park World",
    "kerbalspaceprogram":    "Kerbal Space Program",
    "ksp":                   "Kerbal Space Program",
    "ksp2":                  "Kerbal Space Program 2",
    "spaceengineers":        "Space Engineers",
        "homeworld":             "Homeworld",
    "homeworld3":            "Homeworld 3",
    "stormgate":             "Stormgate",
    "battleforwesnoth":      "Battle for Wesnoth",

    # ── Roguelite / Roguelike ─────────────────────────────────────────────────
    "riskofrain2":           "Risk of Rain 2",
    "ror2":                  "Risk of Rain 2",
    "deepskyderelicts":      "Deep Sky Derelicts",
    "darkestdungeon":        "Darkest Dungeon",
    "darkestdungeon2":       "Darkest Dungeon II",
    "dd2":                   "Darkest Dungeon II",
    "voidstrangers":         "Void Strangers",
    "gunfire":               "Gunfire Reborn",
    "gunfirereborn":         "Gunfire Reborn",
    "monstersancturay":      "Monster Sanctuary",
    "monstersanctuary":      "Monster Sanctuary",
    "roguelegacy":           "Rogue Legacy",
    "roguelegacy2":          "Rogue Legacy 2",
        "slaythespire":          "Slay the Spire",
    "sts":                   "Slay the Spire",
        "monstertrain":          "Monster Train",
    "windmill":              "Windmill",
    "cobaltcore":            "Cobalt Core",
    "griftlands":            "Griftlands",
    "astral":                "Astral Chain",
    "astralchain":           "Astral Chain",
    "peglin":                "Peglin",
    "brotato":               "Brotato",
    "vampire":               "Vampire Survivors",
    "vampiresurvivors":      "Vampire Survivors",
        "20minutestilldawn":     "20 Minutes Till Dawn",
    "holocure":              "HoloCure",

    # ── Fighting ──────────────────────────────────────────────────────────────
    "streetfighter":         "Street Fighter 6",
    "sf6":                   "Street Fighter 6",
    "tekken":                "Tekken",
    "tekken8":               "Tekken 8",
    "mortalkombat":          "Mortal Kombat",
    "mk1":                   "Mortal Kombat 1",
    "mortalkombat1":         "Mortal Kombat 1",
    "guilty":                "Guilty Gear",
    "guiltygearstrive":      "Guilty Gear: Strive",
    "ggst":                  "Guilty Gear: Strive",
    "blazblue":              "BlazBlue",
    "dragonballz":           "Dragon Ball FighterZ",
    "dbfz":                  "Dragon Ball FighterZ",
    "dragonballfighterz":    "Dragon Ball FighterZ",
    "multiversus":           "MultiVersus",
    "nickelodeonallstars":   "Nickelodeon All-Star Brawl",
    "smashbros":             "Super Smash Bros.",
    "smash":                 "Super Smash Bros.",
        "undernight":            "Under Night In-Birth",
    "granblue":              "Granblue Fantasy Versus",
    "gbvsr":                 "Granblue Fantasy Versus: Rising",
    "hellaclash":            "HellaCLASH",

    # ── Tower Defense / Auto Chess ────────────────────────────────────────────
    "bloons":                "Bloons Tower Defense",
    "btd6":                  "Bloons TD 6",
    "blooonstd":             "Bloons TD 6",
    "kingdomrush":           "Kingdom Rush",
    "dota2auto":             "Dota Underlords",
    "autochess":             "Auto Chess",
    "tft2":                  "Teamfight Tactics",

    # ── VR ────────────────────────────────────────────────────────────────────
    "beatsaber":             "Beat Saber",
    "halflifealy":           "Half-Life: Alyx",
    "halflifealyx":          "Half-Life: Alyx",
    "boneworks":             "Boneworks",
    "bonelab":               "Bonelab",
    "gorn":                  "GORN",
    "superhot vr":           "Superhot VR",
    "superhotvr":            "Superhot VR",
    "vrchat":                "VRChat",
    "recroom":               "Rec Room",
    "walkaboutminigolf":     "Walkabout Mini Golf",
    "asgardwrath":           "Asgard's Wrath",
    "asgardswrath":          "Asgard's Wrath",
    "asgardswrath2":         "Asgard's Wrath 2",
    "pistolwhip":            "Pistol Whip",
    "thrill":                "Thrill of the Fight",
    "thrillofthefight":      "Thrill of the Fight",
    
    # ── Valve ─────────────────────────────────────────────────────────────────
    "halflife":              "Half-Life",
    "halflife2":             "Half-Life 2",
    "portal":                "Portal",
    "portal2":               "Portal 2",
    "teamfortress":          "Team Fortress 2",
    "tf2":                   "Team Fortress 2",
    "counterstrike2":        "CS2",
    "leftfordead":           "Left 4 Dead",
    "l4d":                   "Left 4 Dead",
    "l4d2":                  "Left 4 Dead 2",
    "leftfordead2":          "Left 4 Dead 2",
    "dota2game":             "Dota 2",

    # ── Misc Popular ─────────────────────────────────────────────────────────
        "escapefromtarkov":      "Escape from Tarkov",
    "tarkov":                "Escape from Tarkov",
    "eft":                   "Escape from Tarkov",
    "marvelsnap":            "Marvel Snap",
        "gwent":                 "Gwent",
    "heartstone":            "Hearthstone",
    "hearthstone":           "Hearthstone",
    "hs":                    "Hearthstone",
    "legends of runeterra":  "Legends of Runeterra",
    "midnight":              "Midnight Suns",
    "midnightsuns":          "Marvel's Midnight Suns",
    "marvelmidnightsuns":    "Marvel's Midnight Suns",
    "spellslingers":         "Spellslingers",
    "yugioh":                "Yu-Gi-Oh!",
    "duellinks":             "Yu-Gi-Oh! Duel Links",
    "masterduel":            "Yu-Gi-Oh! Master Duel",
    "shadowverse":           "Shadowverse",
    "mythgard":              "Mythgard",
    "elder scrolls legends": "The Elder Scrolls: Legends",
    "tesl":                  "The Elder Scrolls: Legends",
    "teamfightm":            "Teamfight Manager",
    "sims":                  "The Sims",
    "thesims4":              "The Sims 4",
    "sims4":                 "The Sims 4",
    "twopoint":              "Two Point",
    "twopointcampus":        "Two Point Campus",
    "twopointhos":           "Two Point Hospital",
    "twopointhospital":      "Two Point Hospital",
    "unpacking":             "Unpacking",
    "powerw":                "PowerWash Simulator",
    "powerwash":             "PowerWash Simulator",
    "powerwashsimulator":    "PowerWash Simulator",
    "houseflipper":          "House Flipper",
    "houseflipper2":         "House Flipper 2",
        "carmechanic":           "Car Mechanic Simulator",
    "carmecsimulator":       "Car Mechanic Simulator",
    "surgeonsimlat":         "Surgeon Simulator",
    "surgeonsimulator":      "Surgeon Simulator",
    "godfall":               "Godfall",
    "outerworlds":           "The Outer Worlds",
    "theouterworlds":        "The Outer Worlds",
    "themartian":            "The Martian",
    "suicidsquad":           "Suicide Squad",
    "suicidesquad":          "Suicide Squad: Kill the Justice League",
            "legostarhope":          "LEGO Star Wars",
    "legostarhope2":         "LEGO Star Wars",
    "legostarhwars":         "LEGO Star Wars",
    "legostarwars":          "LEGO Star Wars: The Skywalker Saga",
    "legobatman":            "LEGO Batman",
    "legocity":              "LEGO City Undercover",
    "thelongdark":           "The Long Dark",
    "thelongd":              "The Long Dark",
    "longdark":              "The Long Dark",
    "themedium":             "The Medium",
    "themedium2":            "The Medium",
    "spiritfarer":           "Spiritfarer",
            "abzu":                  "Abzû",
    "flowrider":             "Flower",
            "skychildrenofthelight": "Sky: Children of the Light",
    "thatgamecomp":          "That Game Company",
    "firewatch":             "Firewatch",
    "edith":                 "What Remains of Edith Finch",
    "editfinch":             "What Remains of Edith Finch",
    "whatremainsofedithfinch":"What Remains of Edith Finch",
    "gorogoa":               "Gorogoa",
    "tacoma":                "Tacoma",
    "observer":              "Observer",
    "layers of fear":        "Layers of Fear",
    "infra":                 "INFRA",
        "neonwhite":             "Neon White",
    "siractual":             "Sir, You Are Being Hunted",
    "spiritworld":           "Spirit World",
    "ultrakill":             "ULTRAKILL",
    "bodycam":               "Bodycam",
    "marksmanship":          "Marksman",

}

def parse_filename(filename: str) -> dict:
    """
    Parse clip filename into structured metadata.
    Priority order for game detection:
      1. Double-underscore format: GAMENAME__date__time.mp4 → extract GAMENAME directly
      2. Known game name map lookup (handles partial matches)
      3. Unknown (LLaVA vision will fill this in)
    """
    stem = filename.rsplit(".", 1)[0]  # remove extension

    game = "Unknown"

    # ── Priority 1: GAMENAME__date__time format ──────────────────────────────
    # If filename uses double-underscores, the part before the first __ is the game name.
    # This is the format used by most game clip tools (Nvidia ShadowPlay, etc.)
    # We trust this completely — don't let LLaVA override it.
    if "__" in stem:
        raw_game = stem.split("__")[0].strip()
        # Convert ALL_CAPS or snake_case to Title Case for display
        pretty = raw_game.replace("_", " ").replace("-", " ").title()
        # Check if it maps to a known canonical name
        lookup_key = raw_game.lower().replace(" ", "").replace("_", "").replace("-", "")
        if lookup_key in GAME_NAME_MAP:
            game = GAME_NAME_MAP[lookup_key]
        elif pretty and not pretty.replace(" ", "").isdigit():
            # Use the prettified version directly — trust the filename
            game = pretty

    # ── Priority 2: Fuzzy match anywhere in the filename ────────────────────
    if game == "Unknown":
        stem_lower = stem.lower().replace(" ", "").replace("_", "").replace("-", "")
        for key, name in GAME_NAME_MAP.items():
            if key.replace(" ", "") in stem_lower:
                game = name
                break

    # Try to extract date - look for YYYY-MM-DD pattern
    date_match = re.search(r"(\d{4})[_\-\s](\d{2})[_\-\s](\d{2})", stem)
    date_str = ""
    display_date = ""
    if date_match:
        y, m, d = date_match.groups()
        date_str = f"{y}-{m}-{d}"
        try:
            dt = datetime(int(y), int(m), int(d))
            display_date = dt.strftime("%b %d, %Y")
        except Exception:
            display_date = date_str

    # Try to extract time - look for HH-MM-SS or HH_MM_SS pattern after the date
    time_match = re.search(r"(\d{2})[_\-](\d{2})[_\-](\d{2})$", stem.rsplit(date_str, 1)[-1] if date_str else stem)
    time_str = ""
    display_time = ""
    if time_match:
        h, mi, s = time_match.groups()
        time_str = f"{h}:{mi}:{s}"
        try:
            dt = datetime.strptime(f"{h}:{mi}", "%H:%M")
            display_time = dt.strftime("%I:%M %p").lstrip("0")
        except Exception:
            display_time = time_str

    return {
        "game":         game,
        "date_str":     date_str,
        "time_str":     time_str,
        "display_date": display_date,
        "display_time": display_time,
    }


def get_game_key(game_display_name: str) -> str:
    """Convert display name to internal key."""
    return game_display_name.lower().replace(" ", "_")


# ── Game-specific prompt context ──────────────────────────────────────────────

GAME_CONTEXTS = {
    "Valorant": """
GAME: VALORANT (5v5 tactical FPS by Riot Games, buy-round economy)
AGENTS to identify: Jett, Reyna, Phoenix, Sage, Omen, Brimstone, Viper, Killjoy, Cypher, Sova, Breach, Raze, Skye, Yoru, Astra, KAY/O, Chamber, Neon, Fade, Harbor, Gekko, Deadlock, Iso, Clove, Vyse
MAPS to identify: Bind, Haven, Split, Ascent, Icebox, Breeze, Fracture, Pearl, Lotus, Sunset, Abyss
WEAPONS: Vandal, Phantom, Operator, Odin, Ares, Spectre, Bulldog, Guardian, Stinger, Frenzy, Ghost, Sheriff, Classic, Judge, Bucky, Marshal, Shorty
KEY EVENTS (look carefully): 
  - ACE = one player kills all 5 enemies solo (huge event, big announcement text)
  - CLUTCH = winning 1v2, 1v3, 1v4, or 1v5 situation
  - SPIKE PLANTED / SPIKE DEFUSED (bomb mechanics)
  - FIRST BLOOD, HEADSHOT, WALLBANG, FLICK SHOT, NO-SCOPE
  - Thrifty (winning a round spending less money)
HUD ELEMENTS: round timer (top center), score (teams top center), kill feed (top right), ability icons (bottom right Q/E/C/X), money (bottom left), minimap (top left), spike indicator
ROUND TYPES: Pistol round (round 1 and 13), Eco round, Force buy, Half buy, Full buy
ANNOUNCEMENTS TEXT: Look for large text like "ACE", "CLUTCH", "SPIKE PLANTED", "ROUND WIN", "VICTORY", "DEFEAT"
""",

    "Marvel Rivals": """
GAME: MARVEL RIVALS (5v5 hero shooter by NetEase Games)
HEROES to identify: Spider-Man, Iron Man, Thor, Captain America, Black Panther, Scarlet Witch, Storm, Venom, Magneto, Doctor Strange, Groot, Rocket Raccoon, Wolverine, Hela, Luna Snow, Jeff the Land Shark, Namor, Peni Parker, Punisher, Star-Lord, Loki, Mantis, Invisible Woman, Human Torch, Mister Fantastic, The Thing, Black Widow, Hawkeye, Winter Soldier, Squirrel Girl, Adam Warlock, Iron Fist, Moon Knight, Cloak & Dagger
ROLES: Duelist (damage), Vanguard (tank/frontline), Strategist (healer/support)
GAME MODES: Domination (capture and hold points), Convoy (escort payload), Convergence (push objective)
KEY EVENTS: Elimination, Multi-kill, Killing spree, Ultimate ability use, Team wipe (killing all 5 enemies), Objective capture, Payload escort, MVP
HUD: Hero portrait/abilities bottom center, health bar, ultimate charge meter, team health bars, objective progress bar, kill feed, scoreboard (TAB)
TEAM COLORS: One team is typically warm colors (red/orange), other is cool colors (blue/purple)
""",

    "Minecraft": """
GAME: MINECRAFT (sandbox survival/creative game by Mojang/Microsoft)
GAME MODES: Survival, Hardcore, Creative, Adventure, Spectator
SERVER TYPES: SMP (survival multiplayer), PvP server, Skyblock, Bedwars, Hypixel, Mineplex, Factions, Anarchy
BIOMES to identify: Forest, Dark Forest, Plains, Desert, Savanna, Jungle, Swamp, Taiga, Snowy Tundra, Ocean, Mushroom Island, Badlands/Mesa, Nether (various biomes), The End
MOBS to identify: Creeper, Skeleton, Zombie, Enderman, Spider, Witch, Blaze, Ghast, Wither Skeleton, Piglin, Hoglin, Warden, Phantom, Pillager, Ravager, Elder Guardian, Ender Dragon, Wither Boss
RARE/NOTABLE ITEMS: Diamond, Netherite, Elytra, Totem of Undying, Enchanted gear, Trident, Beacon
KEY EVENTS: Death screen (You Died!), Achievement/Advancement unlocked, Boss defeat, Diamond/Netherite found, Rare structure discovered (Village, Temple, Stronghold, End Portal), PvP kill, Explosion from creeper
HUD: Health hearts (bottom left), hunger bar, XP bar, hotbar (bottom center), coordinates (F3 debug screen)
ACTIVITIES: Mining, Building, Farming, Fishing, Trading with villagers, Exploring, Combat, Speedrunning, Redstone engineering
""",

    "Unknown": """
Identify what game is being played by looking at the UI style, graphics, HUD elements, and any visible text.
Look for: game title/logo, HUD layout, character/weapon style, map design, and any announcements.
"""
}


def get_llava_prompt(game: str, frame_index: int, total_frames: int) -> str:
    """
    Build the full LLaVA analysis prompt for a given frame.
    frame_index is 1-based.
    """
    pct = int((frame_index / total_frames) * 100)
    known_game = "" if game == "Unknown" else game

    return f"""Analyze one video frame for a local clip index. This is frame {frame_index} of {total_frames}, about {pct}% through the clip.

Known game from filename: {known_game or "unknown"}

Use the image only. Do not use outside game knowledge. Do not guess.

Strict rules:
- If a thing is not plainly visible or readable in this frame, return "none".
- Do not infer kills, spike/bomb status, round type, map, agent, weapon, rank, score, mood, or highlight status.
- Do not list possibilities.
- Do not include examples or generic game facts.
- Do not describe what usually happens in the game.
- Tags must be copied from visible evidence or simple visible UI elements only.

Return only valid JSON with these exact keys:
{{
  "game": "{known_game or "Unknown"}",
  "scene": "one short literal description of visible pixels only, or none",
  "action": "visible action only, or none",
  "character": "visible character/agent/hero name only if text or portrait clearly identifies it, otherwise none",
  "location": "visible map/place name only if readable text identifies it, otherwise none",
  "onscreen_text": "readable text copied from the frame only, otherwise none",
  "round_info": "readable round/score/objective text only, otherwise none",
  "ui_elements": "visible UI elements, comma-separated",
  "colors": "basic dominant colors only",
  "emotion": "none unless visible face/chat clearly shows emotion",
  "notable": "visible highlight announcement only, otherwise none",
  "confidence": "high, medium, or low",
  "tags": "5-10 evidence-only tags, comma-separated"
}}
"""


GENERIC_TAGS = {
    "gaming", "gameplay", "competitive", "strategy", "strategic", "teamwork",
    "mechanics", "focus", "focused", "attention", "in-game", "match",
    "match in progress", "skillful", "highlight", "online multiplayer",
    "competitive-gaming", "highlight-moment", "player-emotion", "round-type",
}

TRANSCRIPT_TAGS = {
    "insane", "crazy", "let's go", "lets go", "no way", "gg", "ez", "easy",
    "laugh", "laughing", "funny", "haha", "lol", "wtf", "omg",
}

UNRELIABLE_VALUE_PATTERNS = [
    r"\bnot specified\b",
    r"\bnot visible\b",
    r"\bno visible\b",
    r"\bnone visible\b",
    r"\brecent events\b",
    r"\bunknown\b",
    r"\bwithout context\b",
    r"\ball characters\b",
    r"\ball agents\b",
    r"\bdoes not display\b",
    r"\bavailable in valorant\b",
    r"\bimpossible to determine\b",
    r"\bmap location\b",
    r"\bround is taking place\b",
    r"\bcould be\b",
    r"\blikely\b",
    r"\bappears to be\b",
    r"\btypical moment\b",
    r"\bregular moment\b",
    r"\bcommon moment\b",
    r"\bmultiplayer game .* in progress\b",
    r"\bno unusual\b",
    r"\bdoes not seem\b",
]

VALORANT_AGENTS = {
    "jett", "reyna", "phoenix", "sage", "omen", "brimstone", "viper",
    "killjoy", "cypher", "sova", "breach", "raze", "skye", "yoru",
    "astra", "kay/o", "chamber", "neon", "fade", "harbor", "gekko",
    "deadlock", "iso", "clove", "vyse",
}

EVENT_TEXT_TAGS = {
    "ace": "ACE",
    "clutch": "CLUTCH",
    "spikeplant": "SPIKE PLANTED",
    "spike-plant": "SPIKE PLANTED",
    "spike planted": "SPIKE PLANTED",
    "defuse": "DEFUSED",
    "spike-defuse": "DEFUSED",
    "round-win": "ROUND WIN",
    "round win": "ROUND WIN",
    "victory": "VICTORY",
    "defeat": "DEFEAT",
    "thrifty": "THRIFTY",
    "headshot": "HEADSHOT",
    "team-wipe": ("ACE", "TEAM ACE", "FLAWLESS"),
    "pistol-round": ("ROUND 1", "ROUND 13", "PISTOL"),
}


def _is_unreliable_value(value: str) -> bool:
    v = (value or "").strip().lower()
    if not v or v in {"none", "no", "n/a", "unreadable"}:
        return True
    return any(re.search(pattern, v) for pattern in UNRELIABLE_VALUE_PATTERNS)


def _split_values(value: str) -> list:
    return [p.strip() for p in re.split(r"[,|;]+", value or "") if p.strip()]


def _clean_tag(tag: str) -> str:
    tag = tag.strip().lower()
    tag = re.sub(r"[\[\]\"']", "", tag)
    tag = re.sub(r"\s+", "-", tag)
    return tag.strip("-")


def _event_visible(tag: str, visible_text: str) -> bool:
    required = EVENT_TEXT_TAGS.get(tag)
    if not required:
        return True
    if isinstance(required, tuple):
        return any(item in visible_text.upper() for item in required)
    return required in visible_text.upper()


def _any_event_visible(visible_text: str) -> bool:
    text = visible_text.upper()
    for required in EVENT_TEXT_TAGS.values():
        if isinstance(required, tuple):
            if any(item in text for item in required):
                return True
        elif required in text:
            return True
    return False


def _contains_token(text: str, token: str) -> bool:
    return re.search(rf"(?<![a-z0-9]){re.escape(token)}(?![a-z0-9])", text.lower()) is not None


def _filter_frame_analysis(fa: dict) -> dict:
    """Drop values that are probably model prior knowledge rather than evidence."""
    cleaned = dict(fa)
    onscreen_text = cleaned.get("onscreen_text", "")
    event_mentions = [
        required for required in EVENT_TEXT_TAGS.values()
        if isinstance(required, str) and required in onscreen_text.upper()
    ]
    dropped_prompt_examples = len(event_mentions) >= 4
    if dropped_prompt_examples or _is_unreliable_value(onscreen_text):
        cleaned["onscreen_text"] = ""
    if dropped_prompt_examples:
        cleaned["scene"] = ""
        cleaned["action"] = ""
        cleaned["character"] = ""
        cleaned["location"] = ""
        cleaned["notable"] = ""
        cleaned["tags"] = ""

    observed_text = " ".join([
        cleaned.get("onscreen_text", ""),
        cleaned.get("round_info", ""),
    ])

    for key in ("character", "location", "emotion", "notable"):
        if _is_unreliable_value(cleaned.get(key, "")):
            cleaned[key] = ""

    scene_lower = cleaned.get("scene", "").lower()
    if _is_unreliable_value(scene_lower):
        cleaned["scene"] = ""

    character = cleaned.get("character", "")
    char_parts = _split_values(character)
    if len(char_parts) > 2:
        cleaned["character"] = ""
    elif len(char_parts) == 1 and char_parts[0].lower() in VALORANT_AGENTS:
        cleaned["character"] = char_parts[0]

    tags = []
    no_objective_visible = "NO OBJECTIVE STATUS VISIBLE" in observed_text.upper()
    if no_objective_visible and any(word in scene_lower for word in ("spike", "plant", "defus", "objective")):
        cleaned["scene"] = ""
    for raw in _split_values(cleaned.get("tags", "")):
        tag = _clean_tag(raw)
        if not tag or tag in GENERIC_TAGS:
            continue
        if no_objective_visible and tag in {"spike", "objective", "plant", "spikeplant", "spike-plant", "defuse"}:
            continue
        if tag in VALORANT_AGENTS and not _contains_token(observed_text, tag) and cleaned.get("character", "").lower() != tag:
            continue
        if not _event_visible(tag, observed_text):
            continue
        tags.append(tag)
    cleaned["tags"] = ", ".join(dict.fromkeys(tags))

    action = cleaned.get("action", "")
    if _is_unreliable_value(action):
        cleaned["action"] = ""
    else:
        lower_action = action.lower()
        action_tag = _clean_tag(action)
        action_mentions_event = any(word in lower_action for word in EVENT_TEXT_TAGS)
        contradicted_objective = no_objective_visible and any(
            word in lower_action for word in ("spike", "plant", "defus", "objective")
        )
        unsupported_headshot = "headshot" in lower_action and "HEADSHOT" not in observed_text.upper()
        unsupported_spike = any(word in lower_action for word in ("spike", "plant", "defus")) and not any(
            marker in observed_text.upper() for marker in ("SPIKE PLANTED", "SPIKE DEFUSED", "DEFUSED")
        )
        if contradicted_objective or unsupported_headshot or unsupported_spike:
            cleaned["action"] = ""
        elif (action_tag in EVENT_TEXT_TAGS or action_mentions_event) and not _any_event_visible(observed_text):
            cleaned["action"] = ""
        else:
            cleaned["action"] = action.strip().lower()

    notable_tag = _clean_tag(cleaned.get("notable", ""))
    lower_notable = cleaned.get("notable", "").lower()
    if no_objective_visible and any(word in lower_notable for word in ("spike", "plant", "defus", "objective")):
        cleaned["notable"] = ""
    elif any(event in notable_tag for event in EVENT_TEXT_TAGS) and not _any_event_visible(observed_text):
        cleaned["notable"] = ""

    return cleaned


def sanitize_frame_analysis(frame_analysis: dict) -> dict:
    """Public wrapper used before logging or storing model output."""
    if not frame_analysis or "error" in frame_analysis:
        return frame_analysis
    return _filter_frame_analysis(frame_analysis)


def build_clip_summary(frame_analyses: list, transcript: str, meta: dict) -> dict:
    """
    Synthesize all frame analyses and transcript into final clip metadata.
    Returns cleaned, deduplicated tags and a rich summary.
    """
    game = meta.get("game", "Unknown")
    date = meta.get("display_date", "")
    time_s = meta.get("display_time", "")

    # Collect all values across frames
    all_tags = []
    all_text = []
    all_actions = []
    all_characters = set()
    all_locations = set()
    all_notable = []
    all_scenes = []
    all_emotions = set()

    all_llava_games = []  # games detected by LLaVA vision — may differ from filename

    for fa in frame_analyses:
        if not fa:
            continue
        fa = _filter_frame_analysis(fa)
        tags_raw = fa.get("tags", "")
        all_tags.extend([t.strip().lower() for t in tags_raw.split(",") if t.strip()])
        text = fa.get("onscreen_text", "")
        if text and text.lower() != "none":
            all_text.append(text)
        action = fa.get("action", "")
        if action and action.lower() != "none":
            all_actions.append(action.lower())
        char = fa.get("character", "")
        if char and char.lower() not in ("none", "unknown", ""):
            all_characters.add(char)
        loc = fa.get("location", "")
        if loc and loc.lower() not in ("none", "unknown", ""):
            all_locations.add(loc)
        notable = fa.get("notable", "")
        if notable and notable.lower() not in ("none", "no", ""):
            all_notable.append(notable)
        scene = fa.get("scene", "")
        if scene:
            all_scenes.append(scene)
        emotion = fa.get("emotion", "")
        if emotion and emotion.lower() not in ("none", ""):
            all_emotions.add(emotion.lower())
        # Collect game detected by LLaVA
        llava_game = fa.get("game", "")
        if llava_game and llava_game.lower() not in ("none", "unknown", ""):
            all_llava_games.append(llava_game)

    # Resolve the authoritative game name:
    # The filename is ALWAYS trusted if it found something.
    # LLaVA vision voting is ONLY used when filename parsing returned Unknown.
    # This prevents LLaVA from randomly misidentifying a clip whose filename
    # clearly states the game (e.g. ASTRONEER__date.mp4 must stay Astroneer).
    from collections import Counter
    if game == "Unknown" and all_llava_games:
        game_votes = Counter(all_llava_games)
        top_game, top_count = game_votes.most_common(1)[0]
        # Only accept LLaVA's answer if at least 2 frames agreed
        # (avoids single-frame flukes on loading screens etc.)
        if top_count >= 2:
            game = top_game
        elif top_count == 1 and len(all_llava_games) == 1:
            # Only 1 frame analyzed and it found something — accept it
            game = top_game

    # Deduplicate tags, keep most common
    from collections import Counter
    tag_counts = Counter(all_tags)
    final_tags = [tag for tag, _ in tag_counts.most_common(30)]

    # Add game explicitly if not present
    if game.lower() not in [t.lower() for t in final_tags]:
        final_tags.insert(0, game.lower())

    # Add date-based tags
    if date:
        final_tags.append(date.lower().replace(",", "").replace(" ", "-"))

    # Add transcript-based reaction tags only. Gameplay terms from speech stay in
    # the transcript/summary but are not promoted to confirmed visual tags.
    if transcript:
        transcript_lower = transcript.lower()
        for kw in TRANSCRIPT_TAGS:
            if kw in transcript_lower and kw not in final_tags:
                final_tags.append(kw)

    # Build rich summary for semantic search
    chars_str = ", ".join(sorted(all_characters)) if all_characters else "unknown character"
    locs_str = ", ".join(sorted(all_locations)) if all_locations else "unknown location"
    scene_summary = " ".join(all_scenes[:2]) if all_scenes else ""
    notable_summary = " ".join(all_notable[:2]) if all_notable else ""
    emotion_str = ", ".join(sorted(all_emotions)) if all_emotions else ""
    ocr_str = " | ".join(all_text[:5]) if all_text else ""
    transcript_preview = transcript[:300] if transcript else ""

    summary = (
        f"{game} clip"
        + (f" on {date}" if date else "")
        + (f" at {time_s}" if time_s else "")
        + (f". Playing as {chars_str}." if chars_str != "unknown character" else ".")
        + (f" Location: {locs_str}." if locs_str != "unknown location" else "")
        + (f" {scene_summary}" if scene_summary else "")
        + (f" Notable: {notable_summary}" if notable_summary else "")
        + (f" Mood: {emotion_str}." if emotion_str else "")
        + (f" Spoken: {transcript_preview}" if transcript_preview else "")
        + (f" On-screen text: {ocr_str}" if ocr_str else "")
    )

    return {
        "game":           game,          # resolved: LLaVA-detected if filename was Unknown
        "all_tags":       ", ".join(final_tags),
        "summary":        summary.strip(),
        "onscreen_text":  " | ".join(all_text),
        "characters":     ", ".join(sorted(all_characters)),
        "locations":      ", ".join(sorted(all_locations)),
        "actions":        ", ".join(list(dict.fromkeys(all_actions))[:10]),
        "notable":        " | ".join(all_notable),
    }
