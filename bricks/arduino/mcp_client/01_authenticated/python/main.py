# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import os
import time

from arduino.app_bricks.mcp_client import MCPClient, HTTPEndpoint
from arduino.app_bricks.cloud_llm import CloudLLM, CloudModel
from arduino.app_utils import Logger, App


logger = Logger(name="authenticated_mcp_client_example")

github = HTTPEndpoint(
    name="github",
    url="https://api.githubcopilot.com/mcp/",
    token="YOUR_GITHUB_PAT",
)

# Some providers use custom headers instead of a bearer token:
# datadog = HTTPEndpoint(
#     name="datadog",
#     url="https://<your-datadog-mcp-domain>/mcp",
#     headers={
#         "DD-API-KEY": "YOUR_DATADOG_API_KEY",
#         "DD-APPLICATION-KEY": "YOUR_DATADOG_APPLICATION_KEY",
#     },
# )

client = MCPClient(endpoints=[github])

llm = CloudLLM(
    model=CloudModel.GOOGLE_GEMINI,
    # Copy this example, uncomment the next line and set your key to override the API key of the Brick Configuration.
    # api_key="YOUR_API_KEY",
    tools=client.get_tools(),
)


def ask_prompt():
    logger.info(llm.chat("List all private github repositories I have access to."))
    logger.info("======== Example completed. The app stays running: press Stop to close it.")
    while True:
        time.sleep(60)


App.run(user_loop=ask_prompt)
