# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

from arduino.app_bricks.cloud_llm import CloudLLM
from arduino.app_utils import App

# The App runs in a container, where "localhost" is the container itself and not the machine
# running Ollama. Use the IP address of that machine, and make sure Ollama accepts connections
# from the network (e.g. start it with OLLAMA_HOST=0.0.0.0).
llm = CloudLLM(
    model="qwen3.5:0.8b",  # Replace with the actual model name you want to use. Model must be available in your Ollama instance.
    base_url="http://<OLLAMA_HOST_IP>:11434/v1",  # Replace <OLLAMA_HOST_IP>; 11434 is the default Ollama port
    system_prompt="You are a helpful assistant that provides concise answers to questions about historical figures.",
)


def ask_prompt():
    print("\n----- Sending prompt to the model -----")
    for chunk in llm.chat_stream(message="Who was Giuseppe Verdi?"):
        print(chunk, end="", flush=True)
    print("\n----- Response complete -----")
    raise StopIteration


App.run(user_loop=ask_prompt)
