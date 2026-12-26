# SPDX-FileCopyrightText: 2026 Matt Van Horn
#
# SPDX-License-Identifier: MPL-2.0

import runpy
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

APP = Path(__file__).resolve().parents[1] / "inspirational/common/home-climate-monitoring-and-storage/python/main.py"


class HomeClimateTest(unittest.TestCase):
    def test_absolute_humidity_in_grams_per_cubic_meter(self):
        modules = {
            "arduino.app_bricks.dbstorage_tsstore": MagicMock(),
            "arduino.app_bricks.web_ui": MagicMock(),
            "arduino.app_utils": MagicMock(),
        }
        with patch.dict("sys.modules", modules):
            app = runpy.run_path(str(APP))

        stored, sent = {}, {}
        app["db"].write_sample.side_effect = lambda name, value, ts: stored.update({name: value})
        app["ui"].send_message.side_effect = lambda name, message: sent.update({name: message["value"]})

        # Saturated air at 20 °C contains about 17.28 g/m³ of water vapor.
        for rh, expected in ((0, 0.0), (50, 8.64), (100, 17.28)):
            with self.subTest(rh=rh):
                app["record_sensor_samples"](20, rh)
                self.assertAlmostEqual(stored.pop("absolute_humidity"), expected, places=2)
                self.assertAlmostEqual(sent.pop("absolute_humidity"), expected, places=2)
