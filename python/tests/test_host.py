"""The binding reports the stub errors until the host commands land."""

from __future__ import annotations

import json

import pytest

speckit_host = pytest.importorskip("speckit_host")


def test_document_call_returns_json_and_bytes():
    document = speckit_host.Document(max_decoded_values=None)
    text, payload = document.call('{"op":"state"}')
    reply = json.loads(text)
    assert payload == b""
    assert reply["ok"] is True
    assert "state" in reply
    text, _ = document.call("not-json")
    reply = json.loads(text)
    assert reply["ok"] is False
    assert reply["error"]["code"] == "bad_command"


def test_render_refuses_a_wrong_font_hash():
    layout = {
        "renderer_version": "speckit-render/1",
        "width_pt": 100.0,
        "height_pt": 100.0,
        "background": [255, 255, 255, 255],
        "fonts": [
            {
                "id": "body",
                "family": "DejaVu Sans",
                "sha256": "0" * 64,
            }
        ],
        "plot": {"x": 10.0, "y": 10.0, "width": 80.0, "height": 80.0},
        "x": {
            "scale": "log",
            "min": 1.0,
            "max": 10.0,
            "title": "f",
            "title_style": {
                "font_id": "body",
                "size_pt": 8.0,
                "color": [0, 0, 0, 255],
            },
            "tick_style": {
                "font_id": "body",
                "size_pt": 8.0,
                "color": [0, 0, 0, 255],
            },
        },
        "y": {
            "scale": "log",
            "min": 1.0,
            "max": 10.0,
            "title": "asd",
            "title_style": {
                "font_id": "body",
                "size_pt": 8.0,
                "color": [0, 0, 0, 255],
            },
            "tick_style": {
                "font_id": "body",
                "size_pt": 8.0,
                "color": [0, 0, 0, 255],
            },
        },
        "frame_width_pt": 1.0,
        "grid": None,
        "series": [],
        "legend": None,
        "texts": [],
    }
    with pytest.raises(speckit_host.HostError, match="SHA-256"):
        speckit_host.render(json.dumps(layout), {}, [], "png", 1.0)
