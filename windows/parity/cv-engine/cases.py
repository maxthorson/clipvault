"""Asks Python. See ../generate.py for the format.

"evidence" is what `providers/mlx.py` makes of a vision model's answers: the evidence, what it
asked the second time and what it reported. The answers here are invented, whole and cut off
at every letter. NaN and Infinity are left out: Rust reads them as null, see `pyjson.rs`. `session.py` compares the two engines as programs.
"""
from __future__ import annotations

import sys
from types import ModuleType, SimpleNamespace

from clipvault.providers.mlx import MLXVisionProvider

FULL = ('{"game": "Valorant", "scene": "A site, smoke", "action": ["peeks", "plants"], '
        '"characters": "Jett, Sage , Jett,", "locations": ["A Main", " ", null, 3, "A Main"], '
        '"onscreen_text": ["1 : 0", "say \\"hi\\" {now}", "caf\\u00e9"], "notable": {"a": 1}, "tags": ["ace", 1.0, true]}')
ANSWERS = [
    FULL,
    "```json\n" + FULL + "\n```",
    "```\n" + FULL,
    "```" + FULL + "```",
    "Here it is:\n" + FULL + "\nIs that {all}?",
    "[1, 2] {bad} {\"scene\": \"x\"} {\"scene\": \"y\"}",
    '{"game": null, "scene": 0, "action": false, "characters": 7}',
    '{"game": ["a", "b"], "scene": {"k": [1, "it\'s"]}, "action": 2.50, "tags": [{"x": null}, ["y"]]}',
    '{"scene": "tab\there"}',
    '{"a": 1, "b": [1, 2}, "c": 3}',
    '{"a": {"b": 1, "c": 2}, "d": "unfinished',
    '{"scene": "\\ud83d\\ude00 end", "tags": ["\\', '{', "{}", "", "   ", "no object", "```", "``````", "}{", '{"a" 1, "b": 2}',
    '\u00a0{"scene": "\u4e2d\u6587, \u0130", "locations": "\u4e2d, \u6587\u3000"}\u2003',
    '{"scene": "one", "scene": "two", "tags": "a,b"}',
]


def ask(answers):
    """`answers` are [text, finish reason, tokens], one for each time the model is asked."""
    asked, reports, left = [], [], list(answers)

    def generate(_model, _processor, prompt, images, **_):
        asked.append([prompt, len(images or ())])
        text, finish, tokens = left.pop(0)
        return SimpleNamespace(text=text, finish_reason=finish, generation_tokens=tokens)

    fakes = {"mlx_vlm": ModuleType("mlx_vlm"), "mlx_vlm.prompt_utils": ModuleType("mlx_vlm.prompt_utils")}
    fakes["mlx_vlm"].generate = generate
    fakes["mlx_vlm.prompt_utils"].apply_chat_template = lambda _p, _c, text, num_images, **_: text
    before = {name: sys.modules.get(name) for name in fakes}
    sys.modules.update(fakes)
    try:
        provider = MLXVisionProvider("model")
        provider._model = object()
        provider.on_event = lambda kind, **facts: reports.append(
            [kind, {key: value for key, value in facts.items() if key != "model"}])
        found = provider.analyze(["a.jpg", "b.jpg"], "Describe it.")
    finally:
        for name, module in before.items():
            if module is None:
                del sys.modules[name]
            else:
                sys.modules[name] = module
    return {"evidence": found.to_dict() if hasattr(found, "to_dict") else vars(found), "asked": asked, "reports": reports}


def public():
    cases = [[[text, "stop", 40], ["still nothing", "stop", 3]] for text in ANSWERS]
    cases += [[[FULL[:end], "length", 320], ["", "stop", 0]] for end in range(len(FULL))]
    cases += [
        [["no", "stop", 5], [FULL, "stop", 90]],
        [["no", "length", 320], [FULL[:150], "length", 320]],
        [["no", None, None], ['{"scene": "x"}', None, None]],
        [[FULL, None, 320]],
        [[FULL, None, 319]],
    ]
    for case in cases:
        yield "evidence", "evidence", case, ask(case)
