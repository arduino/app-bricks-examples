# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import json
import subprocess

from arduino.app_utils import *
from arduino.app_bricks.keyword_spotting import KeywordSpotting
from arduino.app_peripherals.microphone import Microphone

def on_keyword_detected():
    """Callback function that handles a detected keyword."""
    Bridge.call("keyword_detected")

def pipewire_has_source():
    """True if the PipeWire service answers and offers at least one audio source."""
    try:
        dump = subprocess.run(["pw-dump"], capture_output=True, text=True, timeout=5, check=True)
        return any(
            ((obj.get("info") or {}).get("props") or {}).get("media.class", "").startswith("Audio/Source")
            for obj in json.loads(dump.stdout)
        )
    except (OSError, subprocess.SubprocessError, ValueError):
        return False

if pipewire_has_source():
    # "pipewire" records from whatever PipeWire has set as the default source.
    print("Microphone: PipeWire default source", flush=True)
    spotter = KeywordSpotting(mic=Microphone("pipewire"))
else:
    print("Microphone: no PipeWire source, using the default selection", flush=True)
    spotter = KeywordSpotting()

spotter.on_detect("hey_arduino", on_keyword_detected)

App.run()
