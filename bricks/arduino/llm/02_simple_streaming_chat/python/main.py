# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import time

from arduino.app_bricks.llm import LargeLanguageModel
from arduino.app_utils import App

llm = LargeLanguageModel()


def ask_prompt():
    prompt = "Hi, what can you do as an AI assistant?"
    for chunk in llm.chat_stream(prompt):
        print(chunk, end="", flush=True)
    print()
    # Done: stay idle until the app is stopped
    while True:
        time.sleep(60)


App.run(user_loop=ask_prompt)
