"""Put the blut-knightlm Python payload (apps/blut-knightlm/python) on sys.path."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAYLOAD = ROOT / "apps" / "blut-knightlm" / "python"
if str(PAYLOAD) not in sys.path:
    sys.path.insert(0, str(PAYLOAD))
