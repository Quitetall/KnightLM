//! Tournament scheduling: pairings, standings and how a round resolves.
//!
//! Three formats, each with the rules the design fixes
//! (`40-play-arena-ratings.md` §3):
//!
//! - **Swiss**: `ceil(log2 n) + 2` rounds by default, no repeated pairing, a bye
//!   scores 1, standings order by points → Buchholz → Sonneborn-Berger → wins.
//! - **Knockout**: seeded, first-round byes for the top seeds, and a drawn game
//!   is replayed with colours swapped before the seed advances.
//! - **Double round robin**: every pair twice with colours swapped, ordered by
//!   points → wins → head-to-head.
//!
//! A Swiss round is generated from the standings *after* the previous round, so
//! the pairing depends only on results, never on the order games finished in.

use std::collections::{BTreeMap, BTreeSet};

use crate::game::pgn_tag;
use crate::glicko::{GameKind, seat_competitor};
use crate::ratings::RatingGame;
pub use rbc_wire::{Outcome, SeatRef};

/// Which tournament this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// Pair by score, avoid repeats, `rounds` rounds.
    Swiss { rounds: u32 },
    /// Single elimination.
    Knockout,
    /// Every pair twice, colours swapped.
    DoubleRoundRobin,
}

impl Format {
    /// The default round count for Swiss over `players` entrants.
    pub fn swiss_default_rounds(players: usize) -> u32 {
        if players < 2 {
            return 1;
        }
        // ceil(log2 n) + 2
        let log = (players as f64).log2().ceil() as u32;
        log + 2
    }
}

/// A player in the tournament.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entrant {
    pub id: String,
    /// Lower is stronger. Seeds decide knockout byes and Swiss tie-breaking.
    pub seed: u32,
    /// Competitor id for the rating pool, when this entrant has one.
    pub competitor: Option<String>,
    /// The model seat it plays from. Tournaments stored before seats were
    /// kept have none: their id names the seat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<SeatRef>,
}

impl Entrant {
    /// A model entrant, seeded.
    pub fn model(competitor: impl Into<String>, seed: u32) -> Self {
        let competitor = competitor.into();
        Self {
            id: competitor.clone(),
            seed,
            competitor: Some(competitor),
            seat: None,
        }
    }

    /// The entrant a model seat makes: named, and rated, as its competitor.
    pub fn seat(seat: SeatRef, seed: u32) -> Self {
        Self {
            seat: Some(seat.clone()),
            ..Self::model(seat_competitor(&seat.provider, &seat.model), seed)
        }
    }
}

/// One game to play.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pairing {
    pub white: String,
    pub black: String,
}

/// A finished or pending game.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Game {
    pub white: String,
    pub black: String,
    pub outcome: Option<Outcome>,
}

/// One round.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Round {
    pub number: u32,
    pub games: Vec<Game>,
    /// Swiss only: the player who sat out, which scores 1 and counts as a win.
    /// A knockout seed with a bye advances without scoring, so it is not here.
    pub bye: Option<String>,
}

impl Round {
    /// A round with no games.
    pub fn new(number: u32) -> Self {
        Self {
            number,
            games: Vec::new(),
            bye: None,
        }
    }
}

/// A row of the cross table.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Standing {
    pub id: String,
    pub points: f64,
    pub played: u32,
    pub wins: u32,
    /// Sum of the scores of everyone this player faced.
    pub buchholz: f64,
    /// Sum of beaten opponents' scores plus half of drawn opponents'.
    pub sonneborn_berger: f64,
    /// Opponents already faced, for repeat avoidance.
    pub faced: BTreeSet<String>,
}

/// Everything a tournament needs to schedule the next round.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Tournament {
    pub format: Format,
    pub entrants: Vec<Entrant>,
    pub rounds: Vec<Round>,
    /// Draws waiting for their colour-swapped rematch. A knockout tie is
    /// replayed before anyone else advances; the better seed only advances if
    /// the replay is drawn too.
    pub rematches: Vec<Pairing>,
}

impl Tournament {
    /// Start a tournament.
    pub fn new(format: Format, mut entrants: Vec<Entrant>) -> Self {
        entrants.sort_by_key(|entrant| entrant.seed);
        Self {
            format,
            entrants,
            rounds: Vec::new(),
            rematches: Vec::new(),
        }
    }

    /// The standings after the rounds played so far.
    pub fn standings(&self) -> Vec<Standing> {
        standings(&self.entrants, &self.rounds)
    }

    /// Whether another round can be played.
    pub fn is_finished(&self) -> bool {
        if self.entrants.len() < 2 {
            return true;
        }
        self.rounds.last().is_some_and(round_is_complete) && self.next_round().is_none()
    }

    /// Schedule the next round, or `None` when the format is done.
    pub fn next_round(&self) -> Option<Round> {
        let number = self.rounds.len() as u32 + 1;
        match self.format {
            Format::Swiss { rounds } => {
                if number > rounds || self.entrants.len() < 2 {
                    return None;
                }
                // A Swiss round waits for the last one to finish.
                if self
                    .rounds
                    .last()
                    .is_some_and(|round| round.games.iter().any(|game| game.outcome.is_none()))
                {
                    return None;
                }
                Some(swiss_round(&self.entrants, &self.rounds))
            }
            Format::Knockout => {
                // A drawn tie is replayed, colours swapped, before the bracket
                // moves on.
                if !self.rematches.is_empty() {
                    let mut round = Round::new(number);
                    for pairing in &self.rematches {
                        round.games.push(Game {
                            white: pairing.black.clone(),
                            black: pairing.white.clone(),
                            outcome: None,
                        });
                    }
                    return Some(round);
                }
                if let Some(round) = self.rounds.last() {
                    if round.games.iter().any(|game| game.outcome.is_none()) {
                        return None;
                    }
                    let advanced = self.knockout_field();
                    if advanced.len() <= 1 {
                        return None;
                    }
                    return Some(knockout_round(number, &advanced));
                }
                Some(knockout_round(number, &self.entrants))
            }
            Format::DoubleRoundRobin => {
                let schedule = double_round_robin(&self.entrants);
                schedule.into_iter().nth(number as usize - 1)
            }
        }
    }

    /// Record a result. Returns whether the game belonged to the open round
    /// and had none yet, so a result is never recorded twice.
    pub fn record(&mut self, white: &str, black: &str, outcome: Outcome) -> bool {
        let Some(round) = self.rounds.last_mut() else {
            return false;
        };
        if let Some(game) = round
            .games
            .iter_mut()
            .find(|game| game.white == white && game.black == black && game.outcome.is_none())
        {
            game.outcome = Some(outcome);
            return true;
        }
        false
    }

    /// Begin the next round, keeping whatever it schedules.
    ///
    /// Playing the pending rematches clears them, so the bracket only moves on
    /// once every tie has been decided.
    pub fn start_round(&mut self) -> Option<Round> {
        let round = self.next_round()?;
        self.rematches.clear();
        self.rounds.push(round.clone());
        Some(round)
    }

    /// Carry winners and byes across the bracket, including through a
    /// separate replay round that contains only the drawn pairings.
    fn knockout_field(&self) -> Vec<Entrant> {
        let mut field = self.entrants.clone();
        for (index, round) in self.rounds.iter().enumerate() {
            let replay = self.is_knockout_replay(index);
            for game in &round.games {
                let loser = match game.outcome {
                    Some(Outcome::White) => &game.black,
                    Some(Outcome::Black) => &game.white,
                    Some(Outcome::Draw) if replay => {
                        // Field order is seed order. A second draw advances
                        // the better seed while keeping the real game a draw.
                        if field
                            .iter()
                            .find(|e| e.id == game.white || e.id == game.black)
                            .is_some_and(|entrant| entrant.id == game.white)
                        {
                            &game.black
                        } else {
                            &game.white
                        }
                    }
                    _ => continue,
                };
                field.retain(|entrant| entrant.id != *loser);
            }
        }
        field
    }

    fn is_knockout_replay(&self, index: usize) -> bool {
        let Some(previous) = index.checked_sub(1).and_then(|i| self.rounds.get(i)) else {
            return false;
        };
        let round = &self.rounds[index];
        let draws = previous
            .games
            .iter()
            .filter(|game| game.outcome == Some(Outcome::Draw));
        !round.games.is_empty()
            && draws.count() == round.games.len()
            && round.games.iter().all(|game| {
                previous.games.iter().any(|prior| {
                    prior.outcome == Some(Outcome::Draw)
                        && prior.white == game.black
                        && prior.black == game.white
                })
            })
    }

    /// Queue the colour-swapped rematch for every game that was drawn.
    ///
    /// Called when a round closes; a tie that is drawn again advances by seed,
    /// which is the design's rule.
    pub fn queue_rematches(&mut self) {
        let Some(round) = self.rounds.last() else {
            return;
        };
        if self.is_knockout_replay(self.rounds.len() - 1) {
            return;
        }
        self.rematches = round
            .games
            .iter()
            .filter(|game| game.outcome == Some(Outcome::Draw))
            .map(|game| Pairing {
                white: game.white.clone(),
                black: game.black.clone(),
            })
            .collect();
    }
}

/// The cross table, ordered for the display the design asks for.
pub fn standings(entrants: &[Entrant], rounds: &[Round]) -> Vec<Standing> {
    let mut table: BTreeMap<String, Standing> = BTreeMap::new();
    for entrant in entrants {
        table.insert(
            entrant.id.clone(),
            Standing {
                id: entrant.id.clone(),
                points: 0.0,
                played: 0,
                wins: 0,
                buchholz: 0.0,
                sonneborn_berger: 0.0,
                faced: BTreeSet::new(),
            },
        );
    }

    for round in rounds {
        for game in &round.games {
            let Some(outcome) = game.outcome else {
                continue;
            };
            for (who, other, score) in [
                (&game.white, &game.black, outcome.white_score()),
                (&game.black, &game.white, outcome.black_score()),
            ] {
                if let Some(row) = table.get_mut(who) {
                    row.points += score;
                    row.played += 1;
                    if score == 1.0 {
                        row.wins += 1;
                    }
                    row.faced.insert(other.clone());
                }
            }
        }
        if let Some(row) = round.bye.as_ref().and_then(|bye| table.get_mut(bye)) {
            // A bye scores 1 and is a win for tie-breaking.
            row.points += 1.0;
            row.wins += 1;
            row.played += 1;
        }
    }

    // Buchholz and Sonneborn-Berger need the final scores, so they come second.
    let scores: BTreeMap<String, f64> = table
        .iter()
        .map(|(id, row)| (id.clone(), row.points))
        .collect();
    for round in rounds {
        for game in &round.games {
            let Some(outcome) = game.outcome else {
                continue;
            };
            for (who, other, score) in [
                (&game.white, &game.black, outcome.white_score()),
                (&game.black, &game.white, outcome.black_score()),
            ] {
                let opponent_score = scores.get(other).copied().unwrap_or(0.0);
                if let Some(row) = table.get_mut(who) {
                    row.buchholz += opponent_score;
                    row.sonneborn_berger += match score {
                        1.0 => opponent_score,
                        0.5 => opponent_score / 2.0,
                        _ => 0.0,
                    };
                }
            }
        }
        // A bye is a full point and counts as a win, but it has no opponent, so
        // it contributes nothing to Buchholz or Sonneborn-Berger.
    }

    let mut rows: Vec<Standing> = table.into_values().collect();
    rows.sort_by(|a, b| {
        b.points
            .partial_cmp(&a.points)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                b.buchholz
                    .partial_cmp(&a.buchholz)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(
                b.sonneborn_berger
                    .partial_cmp(&a.sonneborn_berger)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(b.wins.cmp(&a.wins))
            .then(a.id.cmp(&b.id))
    });
    rows
}

/// A Swiss round: score groups, no repeats, a bye for whoever needs one.
fn swiss_round(entrants: &[Entrant], played: &[Round]) -> Round {
    let mut round = Round::new(played.len() as u32 + 1);

    // Odd field: the lowest-placed player who has not had a bye sits out.
    let had_bye: BTreeSet<String> = played
        .iter()
        .filter_map(|round| round.bye.clone())
        .collect();
    let mut available: Vec<String> = entrants.iter().map(|entrant| entrant.id.clone()).collect();

    if !entrants.len().is_multiple_of(2) {
        let table = standings(entrants, played);
        let bye = table
            .iter()
            .rev()
            .find(|row| !had_bye.contains(&row.id))
            .map(|row| row.id.clone())
            .or_else(|| table.last().map(|row| row.id.clone()));
        if let Some(bye) = bye {
            round.bye = Some(bye.clone());
            available.retain(|id| id != &bye);
        }
    }

    // Pair within score groups, strongest first, skipping repeats.
    let table = standings(entrants, played);
    let mut unpaired: Vec<String> = table
        .iter()
        .map(|row| row.id.clone())
        .filter(|id| available.contains(id))
        .collect();

    while unpaired.len() >= 2 {
        let first = unpaired.remove(0);
        let faced = table
            .iter()
            .find(|row| row.id == first)
            .map(|row| row.faced.clone())
            .unwrap_or_default();
        // The nearest opponent that has not already been faced.
        let partner = unpaired
            .iter()
            .position(|candidate| !faced.contains(candidate))
            .unwrap_or(0);
        let second = unpaired.remove(partner);
        let (white, black) = assign_colours(&first, &second, played);
        round.games.push(Game {
            white,
            black,
            outcome: None,
        });
    }
    if let Some(leftover) = unpaired.pop() {
        // Could not pair: the design prefers a bye to a repeated pairing.
        round.bye = Some(leftover);
    }
    round
}

/// Colours alternate: whoever had black fewer times takes white.
fn assign_colours(first: &str, second: &str, played: &[Round]) -> (String, String) {
    let count = |who: &str| -> (u32, u32) {
        let mut white = 0;
        let mut black = 0;
        for round in played {
            for game in &round.games {
                if game.white == who {
                    white += 1;
                }
                if game.black == who {
                    black += 1;
                }
            }
        }
        (white, black)
    };
    let (first_white, first_black) = count(first);
    let (second_white, second_black) = count(second);
    // Fewer whites so far means it is this player's turn to be white.
    if (first_white as i64 - first_black as i64) <= (second_white as i64 - second_black as i64) {
        (first.to_string(), second.to_string())
    } else {
        (second.to_string(), first.to_string())
    }
}

/// Seeded pairings: 1 meets the lowest seed, and the top seeds take the byes.
fn knockout_round(number: u32, entrants: &[Entrant]) -> Round {
    let mut round = Round::new(number);
    let mut field: Vec<Entrant> = entrants.to_vec();
    field.sort_by_key(|entrant| entrant.seed);

    // Pad to a power of two with byes for the best seeds.
    let mut size = 2;
    while size < field.len() {
        size *= 2;
    }
    let byes = size - field.len();

    // The top `byes` seeds sit this round out. They need no record: the next
    // field is everyone who has not lost.
    let mut pool = field.split_off(byes).into_iter();
    // The better seed takes black for balance in the first round.
    while let (Some(top), Some(bottom)) = (pool.next(), pool.next_back()) {
        round.games.push(Game {
            white: bottom.id,
            black: top.id,
            outcome: None,
        });
    }
    round
}

/// Every pair twice, colours swapped, using the circle method.
pub fn double_round_robin(entrants: &[Entrant]) -> Vec<Round> {
    let mut ids: Vec<String> = entrants.iter().map(|e| e.id.clone()).collect();
    ids.sort();
    let rounds = single_round_robin(&ids);
    let mut all: Vec<Round> = Vec::new();
    for (index, games) in rounds.iter().enumerate() {
        let mut round = Round::new(index as u32 + 1);
        for game in games {
            round.games.push(Game {
                white: game.white.clone(),
                black: game.black.clone(),
                outcome: None,
            });
        }
        all.push(round);
    }
    // The second half swaps every colour.
    let offset = rounds.len() as u32;
    for (index, games) in rounds.iter().enumerate() {
        let mut round = Round::new(offset + index as u32 + 1);
        for game in games {
            round.games.push(Game {
                white: game.black.clone(),
                black: game.white.clone(),
                outcome: None,
            });
        }
        all.push(round);
    }
    all
}

fn single_round_robin(ids: &[String]) -> Vec<Vec<Pairing>> {
    let mut field: Vec<Option<String>> = ids.iter().cloned().map(Some).collect();
    if !field.len().is_multiple_of(2) {
        field.push(None); // a phantom opponent means a bye for someone
    }
    let n = field.len();
    let mut rounds = Vec::new();
    for _ in 0..n.saturating_sub(1) {
        let mut pairs = Vec::new();
        for i in 0..n / 2 {
            let left = &field[i];
            let right = &field[n - 1 - i];
            if let (Some(a), Some(b)) = (left, right) {
                // Alternate the colour of the first seat for balance.
                if i.is_multiple_of(2) {
                    pairs.push(Pairing {
                        white: a.clone(),
                        black: b.clone(),
                    });
                } else {
                    pairs.push(Pairing {
                        white: b.clone(),
                        black: a.clone(),
                    });
                }
            }
        }
        rounds.push(pairs);
        // Keep the first entrant fixed and rotate the rest.
        let last = field.pop().expect("field");
        field.insert(1, last);
    }
    rounds
}

/// Whether every game in the round has a result.
pub fn round_is_complete(round: &Round) -> bool {
    round.games.iter().all(|game| game.outcome.is_some())
}

// --- the running tournament ------------------------------------------------

/// Where a tournament is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Status {
    Running,
    Paused,
    Finished,
}

impl Status {
    /// Stable spelling for storage.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Finished => "finished",
        }
    }
}

/// A token cap. Reaching it pauses the tournament; it does not abort the games
/// already running.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Budget {
    /// `None` is no cap.
    #[serde(default, deserialize_with = "cap")]
    pub max_tokens: Option<u64>,
    pub spent_tokens: u64,
}

/// A stored cap. Tournaments stored before a cap could be set hold `u64::MAX`
/// for none.
fn cap<'de, D: serde::Deserializer<'de>>(cap: D) -> Result<Option<u64>, D::Error> {
    let cap: Option<u64> = serde::Deserialize::deserialize(cap)?;
    Ok(cap.filter(|&cap| cap != u64::MAX))
}

impl Budget {
    /// A budget with no ceiling, for a local tournament where tokens are free.
    pub fn unlimited() -> Self {
        Self::default()
    }

    /// Whether another game may start.
    pub fn allows_more(self) -> bool {
        self.max_tokens.is_none_or(|cap| self.spent_tokens < cap)
    }

    /// Record the tokens a game used.
    pub fn spend(&mut self, tokens: u64) {
        self.spent_tokens = self.spent_tokens.saturating_add(tokens);
    }
}

/// A tournament with its queue, its limits and its persisted identity.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Running {
    pub id: String,
    pub name: String,
    pub schedule: Tournament,
    pub status: Status,
    /// How many games may be in flight at once. Local models default to 1,
    /// hosted ones to 2-4.
    pub concurrency: u32,
    pub budget: Budget,
    /// Why the server stopped playing it, when something other than a person
    /// or the budget did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl Running {
    /// Start running a schedule.
    pub fn new(id: impl Into<String>, name: impl Into<String>, schedule: Tournament) -> Self {
        let concurrency = if schedule
            .entrants
            .iter()
            .any(|entrant| entrant.competitor.is_some())
        {
            2
        } else {
            1
        };
        Self {
            id: id.into(),
            name: name.into(),
            schedule,
            status: Status::Running,
            concurrency,
            budget: Budget::unlimited(),
            last_error: None,
        }
    }

    /// Pause: the server stops playing it; a person may still step it.
    pub fn pause(&mut self) {
        if self.status == Status::Running {
            self.status = Status::Paused;
        }
    }

    /// Resume from where it stopped.
    pub fn resume(&mut self) {
        if self.status == Status::Paused {
            self.status = Status::Running;
        }
    }

    /// Whether the server may start a game on its own right now.
    pub fn can_start(&self) -> bool {
        self.status == Status::Running && self.budget.allows_more()
    }

    /// The games to play now, honouring concurrency and the budget: the open
    /// round's unfinished games, or the next round's when it is complete.
    /// Whether to play them is the caller's: a paused tournament still steps.
    ///
    /// The round is opened when nothing is in flight, so a Swiss round never has
    /// two versions of itself: `start_round` refuses while a game is unplayed.
    pub fn next_batch(&mut self) -> Vec<Pairing> {
        if !self.budget.allows_more() {
            return Vec::new();
        }
        let open = self
            .schedule
            .rounds
            .last()
            .map(|round| {
                round
                    .games
                    .iter()
                    .filter(|game| game.outcome.is_none())
                    .map(|game| Pairing {
                        white: game.white.clone(),
                        black: game.black.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let ready = if open.is_empty() {
            match self.schedule.start_round() {
                Some(round) => round
                    .games
                    .into_iter()
                    .map(|game| Pairing {
                        white: game.white,
                        black: game.black,
                    })
                    .collect(),
                None => return Vec::new(),
            }
        } else {
            open
        };

        let limit = self.concurrency.max(1) as usize;
        ready.into_iter().take(limit).collect()
    }

    /// Charge tokens to the budget, pausing at the cap. The cap pauses rather
    /// than kills: games already running still finish.
    pub fn charge(&mut self, tokens: u64) {
        self.budget.spend(tokens);
        if !self.budget.allows_more() {
            self.pause();
        }
    }

    /// Record a finished game and the tokens it used.
    pub fn finish(&mut self, white: &str, black: &str, outcome: Outcome, tokens: u64) -> bool {
        if !self.schedule.record(white, black, outcome) {
            return false;
        }
        self.charge(tokens);
        if self.schedule.format == Format::Knockout
            && self.schedule.rounds.last().is_some_and(round_is_complete)
        {
            self.schedule.queue_rematches();
        }
        if self.schedule.is_finished() {
            self.status = Status::Finished;
        }
        true
    }

    /// Everything decided so far, for the standings projection.
    pub fn standings(&self) -> Vec<Standing> {
        self.schedule.standings()
    }

    /// The last round's finished games between rated competitors, as the
    /// rating pool takes them. `forfeited(board)` says a provider failure
    /// ended that board's game, which nobody's play decided.
    pub fn round_ratings(&self, forfeited: impl Fn(usize) -> bool) -> Vec<RatingGame> {
        let competitor = |id: &str| {
            self.schedule
                .entrants
                .iter()
                .find(|entrant| entrant.id == id)
                .and_then(|entrant| entrant.competitor.clone())
        };
        let Some(round) = self.schedule.rounds.last() else {
            return Vec::new();
        };
        round
            .games
            .iter()
            .enumerate()
            .filter_map(|(board, game)| {
                Some(RatingGame {
                    white: competitor(&game.white)?,
                    black: competitor(&game.black)?,
                    kind: if forfeited(board) {
                        GameKind::ProviderFailed
                    } else {
                        GameKind::ModelVsModel
                    },
                    score: game.outcome?.white_score(),
                })
            })
            .collect()
    }
}

/// A combined PGN: one game per round, headed by the tournament.
///
/// The design asks for the event, round and result headers on each game, so the
/// combined file can be split back apart by a reader.
pub fn combined_pgn(name: &str, rounds: &[Round], games_by_round: &[Vec<String>]) -> String {
    let mut out = String::new();
    for (round_index, round) in rounds.iter().enumerate() {
        let games = games_by_round.get(round_index).cloned().unwrap_or_default();
        for (game_index, game) in round.games.iter().enumerate() {
            let result = game.outcome.map_or("*", Outcome::pgn);
            out.push_str(&pgn_tag("Event", name));
            out.push_str(&format!("[Round \"{}\"]\n", round.number));
            out.push_str(&format!("[Board \"{}\"]\n", game_index + 1));
            out.push_str(&pgn_tag("White", &game.white));
            out.push_str(&pgn_tag("Black", &game.black));
            out.push_str(&format!("[Result \"{result}\"]\n\n"));
            if let Some(moves) = games.get(game_index) {
                out.push_str(moves);
                out.push(' ');
                out.push_str(result);
                out.push('\n');
            }
            out.push('\n');
        }
    }
    out
}
