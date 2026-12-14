# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import time

from arduino.app_bricks.cloud_llm import CloudLLM, CloudModel
from arduino.app_utils import App

llm = CloudLLM(
    model=CloudModel.GOOGLE_GEMINI,
    # Copy this example, uncomment the next line and set your key to override the API key of the Brick Configuration.
    # api_key="YOUR_API_KEY",
)


def ask_prompt():
    print(
        llm.chat(message="Describe the following image. Provide a bullet-point summary of the discovered objects", images=["/app/assets/image.jpg"])
    )
    print("======== Example completed. The app stays running: press Stop to close it.", flush=True)
    while True:
        time.sleep(60)


App.run(user_loop=ask_prompt)
