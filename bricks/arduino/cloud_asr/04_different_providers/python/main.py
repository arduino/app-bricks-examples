# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import time

from arduino.app_utils import App
from arduino.app_bricks.cloud_asr import CloudASR, CloudProvider

# The Brick Configuration holds a single API_KEY, used by this instance.
cloud_asr_openai = CloudASR(provider=CloudProvider.OPENAI_TRANSCRIBE)

# A second provider needs its own key, passed in the code. To try it, copy this example,
# uncomment the following lines and replace the placeholder with your Google API key.
# cloud_asr_google = CloudASR(
#     provider=CloudProvider.GOOGLE_SPEECH,
#     api_key="YOUR_GOOGLE_API_KEY",
# )


def transcribe():
    text = cloud_asr_openai.transcribe()
    print(f"[OpenAI] Detected speech: {text}")

    # text = cloud_asr_google.transcribe()
    # print(f"[Google] Detected speech: {text}")
    print("======== Example completed. The app stays running: press Stop to close it.", flush=True)
    while True:
        time.sleep(60)


App.run(user_loop=transcribe)
