# SPDX-FileCopyrightText: Copyright (C) Arduino s.r.l. and/or its affiliated companies
#
# SPDX-License-Identifier: MPL-2.0

import time

from arduino.app_bricks.tts import TextToSpeech
from arduino.app_utils import App


tts = TextToSpeech()


def runner():
    tts.speak("Hello world, Arduino!")
    # Done: stay idle until the app is stopped
    while True:
        time.sleep(60)


App.run(user_loop=runner)
