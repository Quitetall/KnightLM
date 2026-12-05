# Lichess sample

`lichess_2026-09_sample.pgn.zst` holds the first 3,000 games of the Lichess standard rated
database for September 2026 (`lichess_db_standard_rated_2026-09.pgn.zst` from
<https://database.lichess.org/>), which Lichess releases under CC0. About 470 KB.

Two changes from the original: comments (clock times) and black move numbers (`12...`) are
removed, and player names are replaced by `?`. Game IDs, dates, ratings, openings and moves are
unchanged.

`just sample-corpus` and `model/corpus/test_sample.py` build a 200-game train and 20-game holdout
corpus from it. About 700 of the 3,000 games pass the selection rule (rated blitz or rapid, both
players rated 1600 or more), so it cannot supply much more than that.

Rebuild it from the full month:

```sh
zstdcat lichess_db_standard_rated_2026-09.pgn.zst \
  | awk '/^\[Event /{n++} n>3000{exit} {print}' \
  | sed -E 's/ *\{[^}]*\}//g; s/ [0-9]+\.\.\. / /g; s/^\[(White|Black) "[^"]*"\]/[\1 "?"]/' \
  | zstd -19 -o lichess_2026-09_sample.pgn.zst
```
