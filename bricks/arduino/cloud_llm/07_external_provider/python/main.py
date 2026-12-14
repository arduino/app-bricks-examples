# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import os
import time

from arduino.app_bricks.cloud_llm import CloudLLM
from arduino.app_utils import App

# HOST_IP is the address of the board. If Ollama runs on another machine, use its IP address instead.
# Ollama must accept connections from the network (start it with OLLAMA_HOST=0.0.0.0).
ollama_host = os.environ["HOST_IP"]

llm = CloudLLM(
    model="qwen3.5:0.8b",  # Replace with the actual model name you want to use. Model must be available in your Ollama instance.
    base_url=f"http://{ollama_host}:11434/v1",  # 11434 is the default Ollama port
    system_prompt="You are a helpful assistant that provides concise answers to questions about historical figures.",
)


def ask_prompt():
    print("\n----- Sending prompt to the model -----")
    for chunk in llm.chat_stream(message="Who was Giuseppe Verdi?"):
        print(chunk, end="", flush=True)
    print("\n----- Response complete -----")
    print("======== Example completed. The app stays running: press Stop to close it.", flush=True)
    while True:
        time.sleep(60)


App.run(user_loop=ask_prompt)
