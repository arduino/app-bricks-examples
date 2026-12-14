# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import time

from arduino.app_utils import App
from arduino.app_bricks.cloud_asr import CloudASR

cloud_asr = CloudASR(
    # Copy this example, uncomment the next line and set your key to override the API key of the Brick Configuration.
    # api_key="YOUR_API_KEY",
)


def transcribe():
    with cloud_asr.transcribe_stream() as stream:
        print("Say 'stop' to stop the transcription.")

        for event in stream:
            print(f"{event.type}: {event.data}")
            if event.type == "text" and (event.data or "").lower() == "stop":
                print("Stopping transcription stream...")
                break
    print("======== Example completed. The app stays running: press Stop to close it.", flush=True)
    while True:
        time.sleep(60)


App.run(user_loop=transcribe)
