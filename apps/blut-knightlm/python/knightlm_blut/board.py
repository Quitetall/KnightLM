"""The collate of the `knightlm_board` recipe: blut_core's image-text chat batches.

`train_model` names a collate as `package.module:function`, called with a batch of rows, so the ingredient's settings
(the processor's directory, `seq_len`, what to do with a longer row) come from `board.json` beside this file. The
recipe writes it into the copy of the code that it hashes into the stage's arguments
(`apps/blut-knightlm/src/recipes/knightlm_board.rs`); the repository's own directory has none.
"""

import functools
import json
from pathlib import Path

CONFIG = Path(__file__).with_name("board.json")


@functools.cache
def image_text_chat():
    """The `image_text_chat` ingredient on this copy's settings, built once per process."""
    from blut_core import build_ingredient

    if not CONFIG.is_file():
        raise FileNotFoundError(f"{CONFIG} is missing: the knightlm_board recipe writes it into its copy of the code")
    return build_ingredient("data", "image_text_chat", json.loads(CONFIG.read_text()))


def collate(rows):
    """Rows `{prompt, completion}` or `{prompt, completion, segments}` to one batch; None when every row is too long."""
    return image_text_chat()(rows)
