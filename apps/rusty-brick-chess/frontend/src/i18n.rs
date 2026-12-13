//! Minimal UI translations. Keys are stable identifiers. `t` returns the row's
//! string for the language (Spanish for "es", English otherwise) and an empty
//! string for a key the table lacks. The tests below check that every key the
//! sources name exists, that every row is named by a source, that no key is
//! defined twice, and that every row has both languages. Keys are written out
//! as literals, never built with `format!`, so those checks can see them.

pub const LANGS: [(&str, &str); 2] = [("en", "English"), ("es", "Español")];

const STRINGS: &[(&str, &str, &str)] = &[
    ("nav.home", "Home", "Inicio"),
    ("nav.train", "Train", "Entrenar"),
    ("nav.workbench", "Workbench", "Taller"),
    ("nav.library", "Library", "Biblioteca"),
    ("nav.sections", "Main destinations", "Destinos principales"),
    (
        "home.profile_settings",
        "Profile and linked accounts",
        "Perfil y cuentas vinculadas",
    ),
    (
        "analysis.preview_line",
        "Preview engine line",
        "Previsualizar línea del motor",
    ),
    (
        "analysis.preview_return",
        "Return to game",
        "Volver a la partida",
    ),
    (
        "analysis.preview_ply",
        "Preview {ply}/{count} · {move}",
        "Vista previa {ply}/{count} · {move}",
    ),
    (
        "analysis.preview_invalid",
        "This line cannot be played from the current position.",
        "Esta línea no se puede jugar desde la posición actual.",
    ),
    ("analysis.mode", "Analysis mode", "Modo de análisis"),
    ("analysis.simple", "Simple", "Simple"),
    ("analysis.detailed", "Detailed", "Detallado"),
    (
        "analysis.best_suggestion",
        "Suggested move: {move}",
        "Jugada sugerida: {move}",
    ),
    ("nav.analysis", "Analysis", "Análisis"),
    ("nav.review", "Game review", "Revisión de partida"),
    ("nav.assistant", "Assistant", "Asistente"),
    ("nav.study", "Study", "Estudio"),
    ("nav.compare", "Compare", "Comparar"),
    ("compare.studies", "Studies", "Estudios"),
    ("compare.run", "Compare", "Comparar"),
    ("compare.clear", "Clear scope", "Quitar selección"),
    (
        "compare.pick",
        "Pick two studies to compare.",
        "Elige dos estudios para comparar.",
    ),
    ("compare.same", "No differences.", "Sin diferencias."),
    (
        "compare.different",
        "These studies differ:",
        "Estos estudios difieren:",
    ),
    ("compare.export", "Export Markdown", "Exportar Markdown"),
    ("compare.ask", "Ask the assistant", "Preguntar al asistente"),
    (
        "compare.ask_prompt",
        "Compare {left} and {right}. What are the substantive differences, and what should I look at first?",
        "Compara {left} y {right}. ¿Cuáles son las diferencias de fondo y qué debería mirar primero?",
    ),
    ("compare.change_added", "added", "añadido"),
    ("compare.change_removed", "removed", "quitado"),
    ("compare.change_changed", "changed", "cambiado"),
    ("compare.change_unchanged", "unchanged", "sin cambios"),
    ("compare.filter_changed", "Only changes", "Solo cambios"),
    ("compare.filter_all", "Everything", "Todo"),
    ("compare.done", "done", "hecho"),
    ("compare.export_json", "Export JSON", "Exportar JSON"),
    (
        "compare.need_two",
        "Pick a study for A and one for B.",
        "Elige un estudio para A y otro para B.",
    ),
    (
        "compare.need_scope",
        "Compare two studies first.",
        "Compara primero dos estudios.",
    ),
    (
        "compare.study_fields",
        "What changed in the study",
        "Qué cambió en el estudio",
    ),
    (
        "compare.boards_changed",
        "{count} boards changed",
        "{count} tableros con cambios",
    ),
    ("compare.notes", "Notes", "Notas"),
    ("compare.boards", "Boards", "Tableros"),
    (
        "compare.score",
        "Practice score: A {left} → B {right}",
        "Puntuación de práctica: A {left} → B {right}",
    ),
    (
        "compare.nothing_here",
        "Nothing changed in this chapter.",
        "Nada cambió en este capítulo.",
    ),
    ("compare.board_added", "only in B", "solo en B"),
    ("compare.board_removed", "only in A", "solo en A"),
    ("compare.board_changed", "changed", "cambiado"),
    (
        "compare.show_boards",
        "Show on the boards",
        "Mostrar en los tableros",
    ),
    (
        "compare.moves_from",
        "The moves part after ply {ply}.",
        "Las jugadas se separan tras la semijugada {ply}.",
    ),
    (
        "compare.moves_removed",
        "Only in A: {moves}",
        "Solo en A: {moves}",
    ),
    (
        "compare.moves_added",
        "Only in B: {moves}",
        "Solo en B: {moves}",
    ),
    (
        "compare.shapes_left",
        "Shapes only in A: {items}",
        "Formas solo en A: {items}",
    ),
    (
        "compare.shapes_right",
        "Shapes only in B: {items}",
        "Formas solo en B: {items}",
    ),
    (
        "compare.comments_left",
        "Comments only in A: {items}",
        "Comentarios solo en A: {items}",
    ),
    (
        "compare.comments_right",
        "Comments only in B: {items}",
        "Comentarios solo en B: {items}",
    ),
    ("compare.field_title", "Title", "Título"),
    (
        "compare.field_ordinal",
        "Place in the study",
        "Posición en el estudio",
    ),
    (
        "compare.field_primary",
        "Primary board",
        "Tablero principal",
    ),
    ("compare.field_start", "Start position", "Posición inicial"),
    ("compare.field_description", "Description", "Descripción"),
    ("compare.field_lifecycle", "State", "Estado"),
    ("compare.field_tags", "Tags", "Etiquetas"),
    (
        "compare.ply_of",
        "Ply {ply} of {count}",
        "Semijugada {ply} de {count}",
    ),
    (
        "compare.first_divergence",
        "(they part after ply {ply})",
        "(se separan tras la semijugada {ply})",
    ),
    ("nav.practice", "Practice", "Práctica"),
    ("nav.openings", "Openings", "Aperturas"),
    ("nav.puzzles", "Puzzles", "Problemas"),
    ("nav.stats", "Stats", "Estadísticas"),
    ("play.side_turn", "{side} to move", "Juegan {side}"),
    ("play.return_live", "Return to live", "Volver a la partida"),
    (
        "play.reviewing_ply",
        "Reviewing ply {ply}",
        "Revisando la media jugada {ply}",
    ),
    ("nav.play", "Play", "Jugar"),
    ("play.your_turn", "Your move", "Tu turno"),
    (
        "play.longer_thinking",
        "Longer thinking",
        "Más tiempo para pensar",
    ),
    (
        "play.thinking_hint",
        "Gives compatible LAMU models more tokens before they answer.",
        "Da más tokens a los modelos compatibles de LAMU antes de responder.",
    ),
    (
        "play.knightlm_samples",
        "Move samples",
        "Muestras de jugadas",
    ),
    (
        "play.knightlm_temperature",
        "Sampling temperature",
        "Temperatura de muestreo",
    ),
    (
        "play.knightlm_hint",
        "KnightLM votes among its legal replies. Its direct move breaks ties.",
        "KnightLM vota entre sus respuestas legales. Su jugada directa rompe los empates.",
    ),
    (
        "play.knightlm_vote",
        "KnightLM chose a move with {votes} of {legal} legal votes from {samples} samples. Direct move: {direct}.",
        "KnightLM eligió una jugada con {votes} de {legal} votos legales de {samples} muestras. Jugada directa: {direct}.",
    ),
    ("play.load_model", "Load model", "Cargar modelo"),
    ("play.unload_model", "Unload model", "Descargar modelo"),
    ("play.from_assistant", "Play a game", "Jugar una partida"),
    (
        "play.scan_models",
        "Find local models",
        "Buscar modelos locales",
    ),
    (
        "play.chat_on",
        "Chat with the coach",
        "Charlar con el entrenador",
    ),
    (
        "play.chat_hint",
        "On: the model answers as a coach and can draw on the board. Off: it plays moves only. A competitive game never chats.",
        "Activado: el modelo responde como entrenador y puede dibujar en el tablero. Desactivado: solo juega sus jugadas. Una partida competitiva nunca conversa.",
    ),
    ("play.coach_model", "Coach model", "Modelo entrenador"),
    (
        "play.coach_same",
        "Same as opponent",
        "El mismo que el oponente",
    ),
    ("play.chat_send", "Send", "Enviar"),
    (
        "play.chat_placeholder",
        "Ask about the position",
        "Pregunta sobre la posición",
    ),
    (
        "play.chat_off_note",
        "Chat is off: the model only plays moves.",
        "El chat está desactivado: el modelo solo juega.",
    ),
    (
        "play.coach_pointing",
        "The coach points at ply {ply}",
        "El entrenador señala la jugada {ply}",
    ),
    (
        "play.ai_untimed",
        "Games against a model have no clock.",
        "Las partidas contra un modelo no tienen reloj.",
    ),
    ("play.analyse", "Analyse this game", "Analizar esta partida"),
    ("play.ask_move", "Ask for its move", "Pedir su jugada"),
    (
        "play.premoves",
        "Premoves queued: {count}",
        "Premovimientos en cola: {count}",
    ),
    (
        "play.premove_cancel",
        "Cancel premoves",
        "Cancelar premovimientos",
    ),
    (
        "play.premove_cancel_hint",
        "Right-click the board or press Esc to cancel too",
        "También: clic derecho en el tablero o Esc",
    ),
    ("play.board_faces", "Board faces", "El tablero mira hacia"),
    (
        "play.by_agreement",
        "Draw agreed",
        "Tablas de mutuo acuerdo",
    ),
    ("play.by_checkmate", "By checkmate", "Por jaque mate"),
    (
        "play.by_fifty",
        "By the fifty-move rule",
        "Por la regla de las cincuenta jugadas",
    ),
    (
        "play.by_material",
        "Not enough material to mate",
        "Material insuficiente para dar mate",
    ),
    (
        "play.by_move_limit",
        "The move limit was reached",
        "Se alcanzó el límite de jugadas",
    ),
    ("play.by_resignation", "By resignation", "Por abandono"),
    ("play.by_stalemate", "By stalemate", "Por ahogado"),
    ("play.draw", "Agree a draw", "Acordar tablas"),
    ("play.game_over", "The game is over", "La partida terminó"),
    (
        "play.is_thinking",
        "{name} is thinking…",
        "{name} está pensando…",
    ),
    ("play.leave", "Set up another game", "Preparar otra partida"),
    ("play.model", "Model", "Modelo"),
    (
        "play.model_knightlm_note",
        "Runs on this computer. Weak at chess for now, but explains its moves.",
        "Funciona en este ordenador. Por ahora juega flojo, pero explica sus jugadas.",
    ),
    (
        "play.model_other_note",
        "A model you set up in Settings, or one found on this computer.",
        "Un modelo configurado en Ajustes o encontrado en este ordenador.",
    ),
    (
        "play.model_settings",
        "Model settings",
        "Ajustes del modelo",
    ),
    ("play.new_game", "New game", "Nueva partida"),
    ("play.no_clock", "No clock", "Sin reloj"),
    ("play.no_moves", "No moves yet.", "Aún no hay jugadas."),
    ("play.on_time", "On time", "Por tiempo"),
    ("play.opp_ai", "An AI model", "Un modelo de IA"),
    (
        "play.opp_ai_note",
        "Talks to you about the game as it plays.",
        "Te habla de la partida mientras juega.",
    ),
    ("play.opp_engine", "An engine", "Un motor"),
    (
        "play.opp_engine_note",
        "Stockfish at the strength you choose.",
        "Stockfish con la fuerza que elijas.",
    ),
    ("play.opp_person", "A person", "Una persona"),
    (
        "play.opp_person_note",
        "Pass and play on this device.",
        "Jugad por turnos en este dispositivo.",
    ),
    ("play.over_the_board", "Over the board", "Sobre el tablero"),
    ("play.play", "Play", "Jugar"),
    ("play.random", "Random", "Al azar"),
    ("play.recent", "Recent games", "Partidas recientes"),
    ("play.result_black_won", "Black wins", "Ganan las negras"),
    ("play.result_draw", "Draw", "Tablas"),
    (
        "play.result_line",
        "{why}, after {n} moves.",
        "{why}, tras {n} jugadas.",
    ),
    (
        "play.result_line_1",
        "{why}, after 1 move.",
        "{why}, tras 1 jugada.",
    ),
    ("play.result_over", "Game over", "Partida terminada"),
    ("play.result_white_won", "White wins", "Ganan las blancas"),
    ("play.result_you_lost", "You lost", "Has perdido"),
    ("play.result_you_won", "You won", "Has ganado"),
    (
        "play.saved",
        "Saved to library",
        "Guardada en la biblioteca",
    ),
    ("play.starting", "Starting…", "Empezando…"),
    (
        "play.strength",
        "Strength: about {elo} Elo",
        "Fuerza: unos {elo} Elo",
    ),
    (
        "play.strength_note",
        "Lowest is a casual club player; highest is beyond any human.",
        "Lo más bajo es un jugador de club aficionado; lo más alto supera a cualquier humano.",
    ),
    ("play.time", "Time", "Tiempo"),
    ("play.to_move", "{name} to move", "Juega {name}"),
    (
        "play.turn_board",
        "Turn the board after each move",
        "Girar el tablero tras cada jugada",
    ),
    (
        "play.turn_board_note",
        "Both players use this board.",
        "Los dos jugadores usan este tablero.",
    ),
    ("play.versus", "vs {name}", "contra {name}"),
    ("play.who", "Who are you playing?", "¿Contra quién juegas?"),
    ("play.you_play", "You play", "Juegas con"),
    ("play.resign", "Resign", "Abandonar"),
    ("play.empty", "No matches yet", "Aún no hay partidas"),
    ("play.live", "live", "en vivo"),
    ("play.ended", "ended", "terminada"),
    ("play.step", "Step", "Paso"),
    ("play.step5", "5 plies", "5 jugadas"),
    ("play.stop", "Stop", "Detener"),
    (
        "play.stopped",
        "Stopped before the model answered.",
        "Detenido antes de que el modelo respondiera.",
    ),
    (
        "play.call_busy",
        "This game is already waiting for a model. Wait for it, or stop it.",
        "Esta partida ya espera a un modelo. Espera o detenlo.",
    ),
    ("play.resume", "Resume", "Continuar"),
    ("play.takeback", "Take back", "Deshacer"),
    ("play.rematch", "Rematch", "Revancha"),
    ("play.save", "Save to library", "Guardar en la biblioteca"),
    ("play.export", "Export PGN", "Exportar PGN"),
    ("play.leaderboard", "Leaderboard", "Clasificación"),
    ("play.filter", "Filter competitors", "Filtrar competidores"),
    ("play.competitor", "Competitor", "Competidor"),
    ("play.rating", "Rating", "Puntuación"),
    ("play.conservative", "Conservative", "Conservador"),
    ("play.games", "Games", "Partidas"),
    ("play.legal", "Legal rate", "Tasa legal"),
    ("study.studies", "Studies", "Estudios"),
    ("study.new", "New study", "Nuevo estudio"),
    (
        "study.none",
        "No studies yet. New study starts one with a first chapter.",
        "Aún no hay estudios. Nuevo estudio crea uno con un primer capítulo.",
    ),
    (
        "study.pick",
        "Pick a study to open it.",
        "Elige un estudio para abrirlo.",
    ),
    ("study.chapter_name", "Chapter name", "Nombre del capítulo"),
    ("study.add_chapter", "Add chapter", "Añadir capítulo"),
    ("study.duplicate", "Duplicate", "Duplicar"),
    ("study.move_up", "Move up", "Subir"),
    ("study.move_down", "Move down", "Bajar"),
    ("study.add_board", "Add board", "Añadir tablero"),
    ("study.set_primary", "Set primary", "Marcar principal"),
    ("study.open_board", "Open in Analysis", "Abrir en Análisis"),
    ("anim.off", "Off", "Sin animación"),
    (
        "puzzles.checking",
        "Checking your move with the engine…",
        "Comprobando tu jugada con el motor…",
    ),
    (
        "puzzles.close",
        "Also good: it keeps your chances. The engine's move was {move}.",
        "También buena: mantiene tus opciones. La jugada del motor era {move}.",
    ),
    (
        "db.empty",
        "No games here yet. Import a PGN or your games from an online account; games you finish on the Play page are saved here too.",
        "Aún no hay partidas. Importa un PGN o tus partidas de una cuenta en línea; las partidas que terminas en Jugar también se guardan aquí.",
    ),
    (
        "openings.empty",
        "No game in your Library reaches this position. Import games in the Library to grow the explorer.",
        "Ninguna partida de tu biblioteca llega a esta posición. Importa partidas en la Biblioteca para ampliar el explorador.",
    ),
    ("anim.fast", "Fast", "Rápida"),
    ("anim.normal", "Normal", "Normal"),
    ("anim.slow", "Slow", "Lenta"),
    ("text.title", "Text board", "Tablero de texto"),
    ("text.input", "Move or question", "Jugada o pregunta"),
    ("text.send", "Enter", "Enviar"),
    (
        "text.hint",
        "Type a move (Nf3, e2e4) or: pieces, scan e, scan 4, a square such as d5, turn, moves, legal, fen, help.",
        "Escribe una jugada (Cf3 en inglés: Nf3, o e2e4) o: pieces, scan e, scan 4, una casilla como d5, turn, moves, legal, fen, help.",
    ),
    (
        "text.help",
        "pieces lists every piece. scan e reads the e-file, scan 4 the fourth rank. d5 reads one square. turn says who moves. moves reads the game so far. legal lists the legal moves. fen gives the position. Anything else is played as a move.",
        "pieces enumera las piezas. scan e lee la columna e, scan 4 la cuarta fila. d5 lee una casilla. turn dice a quién le toca. moves lee la partida. legal enumera las jugadas legales. fen da la posición. Lo demás se juega como jugada.",
    ),
    ("text.king", "King", "Rey"),
    ("text.queen", "Queen", "Dama"),
    ("text.rook", "Rook", "Torre"),
    ("text.bishop", "Bishop", "Alfil"),
    ("text.knight", "Knight", "Caballo"),
    ("text.pawn", "Pawn", "Peón"),
    ("text.empty", "empty", "vacía"),
    ("text.file", "{line}-file", "columna {line}"),
    ("text.rank", "rank {line}", "fila {line}"),
    ("text.new_position", "New position.", "Nueva posición."),
    ("text.no_moves", "No moves yet.", "Aún no hay jugadas."),
    (
        "text.legal",
        "{count} legal moves: {moves}",
        "{count} jugadas legales: {moves}",
    ),
    (
        "text.not_understood",
        "{text} is not a legal move or a question. Type help for the list.",
        "{text} no es una jugada legal ni una pregunta. Escribe help para ver la lista.",
    ),
    (
        "text.engine_game",
        "In a game against the engine, play your moves on the Play page.",
        "En una partida contra el motor, juega en la página Jugar.",
    ),
    (
        "text.skip",
        "Skip to the text board",
        "Ir al tablero de texto",
    ),
    ("text.on", "Text mode: on", "Modo texto: activado"),
    ("text.off", "Text mode: off", "Modo texto: desactivado"),
    (
        "text.setting",
        "Text mode: the Analysis board as text, for a screen reader or the keyboard",
        "Modo texto: el tablero de Análisis como texto, para lector de pantalla o teclado",
    ),
    (
        "study.note_pick",
        "Pick a move to comment on it.",
        "Elige una jugada para comentarla.",
    ),
    (
        "study.comment_on",
        "Comment on {move}",
        "Comentario a {move}",
    ),
    (
        "study.comment_placeholder",
        "What this move is about",
        "De qué trata esta jugada",
    ),
    ("study.marks", "Move mark", "Signo de la jugada"),
    (
        "study.shapes_hint",
        "Right-drag on the board to draw arrows and circles. They are saved with this position.",
        "Arrastra con el botón derecho para dibujar flechas y círculos. Se guardan con esta posición.",
    ),
    ("study.comments", "Comments", "Comentarios"),
    (
        "study.practise",
        "Practise this line",
        "Practicar esta línea",
    ),
    ("study.stop_practice", "Back to editing", "Volver a editar"),
    (
        "study.practice_turn",
        "Your move: {move}",
        "Tu jugada: {move}",
    ),
    (
        "study.practice_find",
        "Play the move from the study.",
        "Juega la jugada del estudio.",
    ),
    (
        "study.practice_wrong",
        "Not the study move. Try again.",
        "No es la jugada del estudio. Inténtalo de nuevo.",
    ),
    ("study.practice_right", "Yes: {move}.", "Sí: {move}."),
    (
        "study.practice_next",
        "Now the next move.",
        "Ahora la siguiente.",
    ),
    ("study.practice_done", "Line done", "Línea terminada"),
    (
        "study.practice_score",
        "{first} of {total} found first time. The chapter is marked practised.",
        "{first} de {total} a la primera. El capítulo queda marcado como practicado.",
    ),
    ("study.show_move", "Show the move", "Mostrar la jugada"),
    ("study.practice_restart", "Start again", "Empezar de nuevo"),
    ("study.play_black", "Play Black instead", "Jugar con negras"),
    (
        "study.play_white",
        "Play White instead",
        "Jugar con blancas",
    ),
    (
        "study.no_chapter",
        "Choose a chapter.",
        "Elige un capítulo.",
    ),
    ("study.notes", "Notes", "Notas"),
    ("study.preview", "Preview", "Vista previa"),
    ("study.edit", "Edit", "Editar"),
    ("study.publish", "Publish", "Publicar"),
    ("study.description", "Description", "Descripción"),
    ("study.tags", "Tags", "Etiquetas"),
    (
        "study.done",
        "Mark this chapter done",
        "Marcar este capítulo como hecho",
    ),
    ("study.progress", "Chapters done", "Capítulos hechos"),
    (
        "study.score_title",
        "Last practice: the share of moves found at the first try",
        "Última práctica: la parte de las jugadas halladas al primer intento",
    ),
    (
        "study.no_board",
        "This chapter has no board yet.",
        "Este capítulo aún no tiene tablero.",
    ),
    ("study.lifecycle", "Study actions", "Acciones del estudio"),
    ("study.draft", "draft", "borrador"),
    ("study.published", "published", "publicado"),
    ("study.locked", "locked", "bloqueado"),
    ("study.version", "v{version}", "v{version}"),
    ("study.lock", "Lock", "Bloquear"),
    ("study.unlock", "Unlock", "Desbloquear"),
    (
        "study.locked_note",
        "Locked: unlock it to edit, publish or delete it.",
        "Bloqueado: desbloquéalo para editarlo, publicarlo o eliminarlo.",
    ),
    ("study.copy", "Copy", "Copiar"),
    (
        "study.copied",
        "Copied to “{title}”.",
        "Copiado a «{title}».",
    ),
    (
        "study.copied_from",
        "Copy of “{title}”.",
        "Copia de «{title}».",
    ),
    (
        "study.copied_from_gone",
        "Copy of a deleted study.",
        "Copia de un estudio eliminado.",
    ),
    ("study.reopen", "Reopen as draft", "Reabrir como borrador"),
    ("study.versions", "Versions", "Versiones"),
    (
        "study.branch",
        "New draft from v{version}",
        "Nuevo borrador desde v{version}",
    ),
    (
        "study.branched",
        "Opened the draft “{title}”.",
        "Se abrió el borrador «{title}».",
    ),
    (
        "study.branched_from",
        "Draft from “{title}” v{version}.",
        "Borrador de «{title}» v{version}.",
    ),
    (
        "study.branched_from_gone",
        "Draft from v{version} of a deleted study.",
        "Borrador de la v{version} de un estudio eliminado.",
    ),
    ("study.export", "Export .rbcstudy", "Exportar .rbcstudy"),
    ("study.export_pgn", "Export PGN", "Exportar PGN"),
    ("study.delete", "Delete study", "Eliminar estudio"),
    (
        "study.delete_confirm",
        "Delete “{title}”? Its chapters, versions, progress and the boards only it uses go with it. This cannot be undone.",
        "¿Eliminar «{title}»? Se eliminan con él sus capítulos, versiones, progreso y los tableros que solo usa él. No se puede deshacer.",
    ),
    (
        "study.deleted",
        "Deleted “{title}”.",
        "Se eliminó «{title}».",
    ),
    ("study.import", "Import a study", "Importar un estudio"),
    (
        "study.import_title",
        "Title (optional)",
        "Título (opcional)",
    ),
    (
        "study.import_file",
        "Import a .rbcstudy or PGN file",
        "Importar un archivo .rbcstudy o PGN",
    ),
    ("study.import_paste", "Or paste PGN", "O pega un PGN"),
    (
        "study.import_pasted",
        "Import pasted PGN",
        "Importar el PGN pegado",
    ),
    (
        "study.imported",
        "Imported “{title}” (chapters: {chapters}, boards: {boards}).",
        "Se importó «{title}» (capítulos: {chapters}, tableros: {boards}).",
    ),
    (
        "study.import_unknown",
        "Not imported: {fields}.",
        "No importado: {fields}.",
    ),
    (
        "study.import_unreadable",
        "{name} is not a readable .rbcstudy file.",
        "{name} no es un archivo .rbcstudy legible.",
    ),
    ("study.new_title", "New study", "Nuevo estudio"),
    ("study.first_chapter", "Chapter 1", "Capítulo 1"),
    ("study.chapter_n", "Chapter {n}", "Capítulo {n}"),
    ("study.board", "Board", "Tablero"),
    (
        "study.delete_chapter",
        "Delete this chapter",
        "Eliminar este capítulo",
    ),
    ("study.notes_saved", "Notes saved.", "Notas guardadas."),
    (
        "study.published_version",
        "Published v{version}.",
        "Publicado v{version}.",
    ),
    (
        "study.tags_placeholder",
        "opening, tactics",
        "apertura, táctica",
    ),
    (
        "study.rename_chapter",
        "Rename this chapter",
        "Renombrar este capítulo",
    ),
    (
        "study.choose_board",
        "Choose a board first.",
        "Elige primero un tablero.",
    ),
    ("study.start_position", "Start position", "Posición inicial"),
    (
        "study.fen_placeholder",
        "FEN; empty for the standard start",
        "FEN; vacío para la posición inicial normal",
    ),
    (
        "study.fen_from_analysis",
        "From the Analysis board",
        "Desde el tablero de Análisis",
    ),
    (
        "study.fen_invalid",
        "Not a valid position (FEN).",
        "No es una posición válida (FEN).",
    ),
    (
        "study.replace_moves",
        "Play {move} here and remove the {count} moves after this point? Their comments and shapes go too; the old line stays in the board's history.",
        "¿Jugar {move} aquí y quitar las {count} jugadas desde este punto? Sus comentarios y formas también se van; la línea anterior queda en el historial del tablero.",
    ),
    (
        "study.moves_refused",
        "This board's moves cannot change: its study is published or the board is locked. Copy the study to edit it.",
        "Las jugadas de este tablero no pueden cambiar: su estudio está publicado o el tablero está bloqueado. Copia el estudio para editarlo.",
    ),
    ("play.turns", "Turns", "Turnos"),
    ("play.tokens", "Tokens", "Tokens"),
    ("play.wins", "W", "V"),
    ("play.tournaments", "Tournaments", "Torneos"),
    (
        "play.tournament_step_hint",
        "Advance this game from the tournament.",
        "Avanza esta partida desde el torneo.",
    ),
    (
        "play.no_tournaments",
        "No tournaments yet",
        "Aún no hay torneos",
    ),
    (
        "play.tournament_name",
        "Tournament name",
        "Nombre del torneo",
    ),
    ("play.format", "Format", "Formato"),
    ("play.format_rr", "Double round robin", "Doble round robin"),
    ("play.format_swiss", "Swiss", "Suizo"),
    ("play.format_knockout", "Knockout", "Eliminación"),
    ("tour.rounds", "Rounds", "Rondas"),
    ("tour.rounds_auto", "auto", "auto"),
    ("tour.concurrency", "Games at once", "Partidas a la vez"),
    ("tour.cap", "Token cap", "Límite de tokens"),
    ("tour.no_cap", "no cap", "sin límite"),
    ("tour.competitors", "Competitors", "Competidores"),
    (
        "tour.seat_bot",
        "Test bot (random moves)",
        "Bot de prueba (jugadas al azar)",
    ),
    ("tour.seat_knightlm", "KnightLM", "KnightLM"),
    ("tour.seat_lamu", "KnightLM on LAMU", "KnightLM en LAMU"),
    (
        "tour.seat_default",
        "{url} (default)",
        "{url} (predeterminado)",
    ),
    (
        "tour.chosen_one",
        "{n} competitor chosen",
        "{n} competidor elegido",
    ),
    (
        "tour.chosen_many",
        "{n} competitors chosen",
        "{n} competidores elegidos",
    ),
    (
        "tour.pick_two",
        "Choose at least two competitors.",
        "Elige al menos dos competidores.",
    ),
    ("tour.create", "Create tournament", "Crear torneo"),
    ("tour.created", "Created {name}", "Creado {name}"),
    ("tour.run", "Run", "Jugar"),
    (
        "tour.log_running",
        "Running: the games play on their own",
        "En marcha: las partidas se juegan solas",
    ),
    ("tour.log_paused", "Paused", "En pausa"),
    (
        "tour.log_step",
        "Step: {started} started, {advanced} moved, {completed} finished",
        "Paso: {started} empezadas, {advanced} avanzadas, {completed} terminadas",
    ),
    ("tour.status", "Status: {status}", "Estado: {status}"),
    ("tour.status_running", "Running", "En marcha"),
    ("tour.status_paused", "Paused", "En pausa"),
    ("tour.status_finished", "Finished", "Terminado"),
    ("tour.tokens_spent", "Tokens: {spent}", "Tokens: {spent}"),
    (
        "tour.tokens_of_cap",
        "Tokens: {spent} of {cap}",
        "Tokens: {spent} de {cap}",
    ),
    ("tour.set_cap", "Set cap", "Fijar límite"),
    (
        "tour.cap_saved",
        "Token cap saved",
        "Límite de tokens guardado",
    ),
    ("tour.stopped", "Stopped: {error}", "Detenido: {error}"),
    ("tour.round", "Round {n}", "Ronda {n}"),
    ("tour.bye", "{name}: bye", "{name}: descansa"),
    (
        "tour.open_game",
        "Open this game in Play",
        "Abrir esta partida en Jugar",
    ),
    (
        "tour.by_illegal_move",
        "By an illegal move",
        "Por jugada ilegal",
    ),
    (
        "tour.by_provider_failure",
        "Forfeit: the provider failed",
        "Pérdida: falló el proveedor",
    ),
    ("tour.points", "Points", "Puntos"),
    ("tour.buchholz", "Buchholz", "Buchholz"),
    (
        "tour.sonneborn_berger",
        "Sonneborn-Berger",
        "Sonneborn-Berger",
    ),
    ("tour.rd", "RD", "RD"),
    ("tour.change", "Change", "Cambio"),
    ("tour.retried", "Retried moves", "Jugadas con reintento"),
    ("tour.errors", "Errors", "Errores"),
    ("tour.latency", "Avg. latency", "Latencia media"),
    ("tour.time", "Time", "Tiempo"),
    ("tour.model", "Model", "Modelo"),
    ("tour.moves", "Moves", "Jugadas"),
    (
        "tour.unrated",
        "Models without a rating",
        "Modelos sin puntuación",
    ),
    (
        "tour.no_ratings",
        "No rated games yet: run a tournament between models.",
        "Aún no hay partidas puntuadas: juega un torneo entre modelos.",
    ),
    ("tour.export_csv", "Export CSV", "Exportar CSV"),
    ("tour.export_json", "Export JSON", "Exportar JSON"),
    (
        "tour.rebuild",
        "Recompute ratings",
        "Recalcular puntuaciones",
    ),
    (
        "tour.rebuilt",
        "Ratings recomputed from every rated game",
        "Puntuaciones recalculadas con todas las partidas puntuadas",
    ),
    (
        "play.claim_draw",
        "Claim a draw (threefold repetition)",
        "Reclamar tablas (triple repetición)",
    ),
    (
        "play.by_threefold",
        "By threefold repetition",
        "Por triple repetición",
    ),
    (
        "play.by_fivefold",
        "By fivefold repetition",
        "Por quíntuple repetición",
    ),
    ("play.opp_watch", "Two models", "Dos modelos"),
    (
        "play.opp_watch_note",
        "Watch them play and read why they move",
        "Míralos jugar y lee por qué mueven",
    ),
    ("play.watch_start", "Watch", "Ver"),
    (
        "play.watch_note",
        "Models play without a clock. Step through the game; the reasoning each side keeps shows under the moves.",
        "Los modelos juegan sin reloj. Avanza la partida paso a paso; el razonamiento que guarda cada bando aparece bajo las jugadas.",
    ),
    (
        "play.keep_white_reasoning",
        "Show White's reasoning",
        "Mostrar el razonamiento de las blancas",
    ),
    (
        "play.keep_black_reasoning",
        "Show Black's reasoning",
        "Mostrar el razonamiento de las negras",
    ),
    (
        "play.reasoning_for",
        "Reasoning for {move}",
        "Razonamiento de {move}",
    ),
    (
        "play.no_reasoning",
        "No reasoning was kept for this move.",
        "No se guardó razonamiento para esta jugada.",
    ),
    ("play.paused", "Paused", "En pausa"),
    ("play.game_mode", "Game", "Partida"),
    ("play.casual", "Casual", "Amistosa"),
    ("play.competitive", "Competitive", "Competitiva"),
    (
        "play.casual_note",
        "Take backs and chat are on.",
        "Se puede deshacer y charlar.",
    ),
    (
        "play.competitive_note",
        "No take backs and no chat. The model's reasoning is shown after the game.",
        "Sin deshacer ni charla. El razonamiento del modelo se muestra al terminar la partida.",
    ),
    (
        "play.competitive_game",
        "Competitive game: no take backs, no chat. The model's reasoning is shown after the game.",
        "Partida competitiva: sin deshacer ni charla. El razonamiento del modelo se muestra al terminar.",
    ),
    ("play.test_bot", "Test bot", "Bot de prueba"),
    (
        "play.default_model",
        "Default model",
        "Modelo predeterminado",
    ),
    (
        "play.engine_elo",
        "Engine, about {elo} Elo",
        "Motor, unos {elo} Elo",
    ),
    (
        "play.engine_full",
        "Engine, full strength",
        "Motor, a máxima fuerza",
    ),
    (
        "play.random_moves",
        "Random legal moves",
        "Jugadas legales al azar",
    ),
    ("play.ai_model", "AI model", "Modelo de IA"),
    (
        "play.ai_model_at",
        "AI model, {provider}",
        "Modelo de IA, {provider}",
    ),
    (
        "play.test_bot_option",
        "Test bot (random moves)",
        "Bot de prueba (jugadas al azar)",
    ),
    ("play.lamu_option", "KnightLM on LAMU", "KnightLM en LAMU"),
    (
        "play.default_option",
        "{model} (default)",
        "{model} (predeterminado)",
    ),
    ("play.lamu_loading", "Loading {model}…", "Cargando {model}…"),
    (
        "play.lamu_unloading",
        "Unloading {model}…",
        "Descargando {model}…",
    ),
    (
        "play.lamu_loaded",
        "{model} is loaded",
        "{model} está cargado",
    ),
    (
        "play.lamu_unloaded",
        "{model} is unloaded",
        "{model} está descargado",
    ),
    (
        "play.choose_model",
        "Choose a model first.",
        "Elige un modelo primero.",
    ),
    (
        "play.no_setup",
        "This game has no stored setup.",
        "Esta partida no guarda su configuración.",
    ),
    (
        "play.nothing_saved",
        "Nothing was saved.",
        "No se guardó nada.",
    ),
    (
        "play.went_wrong",
        "Something went wrong. Please try again.",
        "Algo salió mal. Inténtalo de nuevo.",
    ),
    ("play.start_position", "Start position", "Posición inicial"),
    ("play.start_standard", "Standard", "Estándar"),
    ("play.start_chess960", "Chess960", "Chess960"),
    (
        "play.chess960_note",
        "Chess960 starts from a random one of 960 positions. Models play standard chess only.",
        "Chess960 empieza desde una de 960 posiciones al azar. Los modelos solo juegan ajedrez estándar.",
    ),
    ("nav.settings", "Settings", "Ajustes"),
    ("top.search", "Search", "Buscar"),
    (
        "home.welcome",
        "Welcome back, {name}",
        "Bienvenido de nuevo, {name}",
    ),
    ("home.local_account", "Local account", "Cuenta local"),
    ("home.save_profile", "Save profile", "Guardar perfil"),
    ("home.recent", "Recent games", "Partidas recientes"),
    ("home.profile", "Player profile", "Perfil del jugador"),
    ("home.quick", "Quick actions", "Acciones rápidas"),
    (
        "home.import",
        "Import / browse games",
        "Importar / ver partidas",
    ),
    (
        "home.new_analysis",
        "New analysis board",
        "Nuevo tablero de análisis",
    ),
    ("home.solve", "Solve a puzzle", "Resolver un puzzle"),
    ("home.train", "Train a repertoire", "Entrenar un repertorio"),
    ("db.import_file", "Import file…", "Importar archivo…"),
    ("db.all_games", "All games", "Todas las partidas"),
    ("db.recent_files", "Recent files", "Archivos recientes"),
    ("settings.title", "Settings", "Ajustes"),
    ("settings.group_general", "General", "General"),
    ("settings.group_look", "Look and board", "Aspecto y tablero"),
    ("settings.group_feel", "Moves and sound", "Jugadas y sonido"),
    (
        "settings.group_access",
        "Accessibility and keys",
        "Accesibilidad y teclas",
    ),
    (
        "settings.group_engine",
        "Engines and models",
        "Motores y modelos",
    ),
    ("settings.language", "Language", "Idioma"),
    ("settings.engines", "Engines", "Motores"),
    ("settings.sounds", "Sound", "Sonido"),
    ("settings.keybinds", "Keybinds", "Atajos de teclado"),
    (
        "settings.custom_pieces",
        "Custom piece sets",
        "Piezas personalizadas",
    ),
    ("practice.guess", "Guess the move", "Adivina la jugada"),
    (
        "practice.spar_from_here",
        "Spar from here",
        "Practicar desde aquí",
    ),
    ("practice.spar", "Sparring", "Sparring"),
    (
        "practice.position_unavailable",
        "The match position did not load.",
        "No se cargó la posición de la partida.",
    ),
    ("practice.match", "Engine match", "Partida de motores"),
    ("analysis.analyze", "Analyze", "Analizar"),
    ("analysis.lines", "Lines", "Líneas"),
    ("analysis.all_engines", "All engines", "Todos los motores"),
    ("analysis.analyzing", "Analyzing…", "Analizando…"),
    ("analysis.classify", "Classify game", "Clasificar partida"),
    ("analysis.classifying", "Classifying…", "Clasificando…"),
    (
        "analysis.delete_from",
        "Delete from here",
        "Borrar desde aquí",
    ),
    ("analysis.promote", "Promote variation", "Promover variante"),
    ("analysis.add_line", "Add line", "Añadir línea"),
    (
        "analysis.add_game",
        "Add whole game",
        "Añadir partida completa",
    ),
    (
        "analysis.play_engine",
        "Play vs engine",
        "Jugar contra el motor",
    ),
    ("analysis.record_moves", "Record moves", "Registrar jugadas"),
    ("analysis.edit_moves", "Edit moves", "Editar jugadas"),
    ("analysis.send", "Send", "Enviar"),
    ("analysis.console", "Console", "Consola"),
    ("analysis.ai", "AI", "IA"),
    (
        "analysis.export_report",
        "Export report",
        "Exportar informe",
    ),
    ("analysis.cloud_eval", "Cloud eval", "Evaluación en la nube"),
    (
        "analysis.cloud_missing",
        "no cloud evaluation",
        "sin evaluación en la nube",
    ),
    ("analysis.annotate", "Annotate game", "Anotar partida"),
    ("db.games", "Games", "Partidas"),
    ("db.players", "Players", "Jugadores"),
    ("db.events", "Events", "Eventos"),
    ("db.collections", "Collections", "Colecciones"),
    (
        "db.most_active",
        "Most active players",
        "Jugadores más activos",
    ),
    ("db.statistics", "Statistics", "Estadísticas"),
    ("db.draws", "Draws", "Tablas"),
    ("db.manage", "Manage collection…", "Gestionar colección…"),
    (
        "db.delete_game",
        "Delete this game?",
        "¿Eliminar esta partida?",
    ),
    (
        "db.delete_collection",
        "Delete this collection?",
        "¿Eliminar esta colección?",
    ),
    ("db.import_pgn", "Import PGN", "Importar PGN"),
    ("db.apply_filters", "Apply filters", "Aplicar filtros"),
    ("db.clear_filters", "Clear filters", "Borrar filtros"),
    ("db.find_position", "Find position", "Buscar posición"),
    (
        "db.partial",
        "partial (pieces only)",
        "parcial (solo piezas)",
    ),
    ("db.from", "From", "Desde"),
    ("db.to", "To", "Hasta"),
    ("db.result", "Result", "Resultado"),
    ("db.moves", "Moves", "Jugadas"),
    ("db.vs", "{white} vs {black}", "{white} contra {black}"),
    ("db.count", "{n} games", "{n} partidas"),
    ("db.count_1", "1 game", "1 partida"),
    (
        "db.filters",
        "Filters and position search",
        "Filtros y búsqueda por posición",
    ),
    ("db.elo", "Elo", "Elo"),
    ("db.elo_min", "min", "mín"),
    ("db.elo_max", "max", "máx"),
    ("db.variant", "Variant", "Variante"),
    ("variant.standard", "Standard", "Estándar"),
    ("variant.chess960", "Chess960", "Chess960"),
    ("variant.atomic", "Atomic", "Atómico"),
    ("variant.antichess", "Antichess", "Antiajedrez"),
    (
        "variant.kingofthehill",
        "King of the Hill",
        "Rey de la colina",
    ),
    ("variant.3check", "Three-check", "Tres jaques"),
    ("variant.crazyhouse", "Crazyhouse", "Crazyhouse"),
    ("variant.racingkings", "Racing Kings", "Carrera de reyes"),
    ("variant.horde", "Horde", "Horda"),
    ("db.sort", "Sort", "Ordenar"),
    ("db.new_database", "New database…", "Nueva base de datos…"),
    ("db.any", "Any", "Cualquiera"),
    ("db.unfinished", "Unfinished", "Sin terminar"),
    ("db.white_wins", "White wins", "Ganan blancas"),
    ("db.black_wins", "Black wins", "Ganan negras"),
    ("db.draw", "Draw", "Tablas"),
    ("openings.explorer", "Explorer", "Explorador"),
    ("openings.repertoires", "Repertoires", "Repertorios"),
    ("openings.train", "Train", "Entrenar"),
    (
        "openings.import_into",
        "Import into selected repertoire",
        "Importar al repertorio seleccionado",
    ),
    ("puzzles.rating", "Rating", "Puntuación"),
    ("settings.sound_theme", "Sound theme", "Tema de sonido"),
    ("settings.volume", "Volume", "Volumen"),
    (
        "settings.animation",
        "Move animation (0 = instant)",
        "Animación de jugadas (0 = instantánea)",
    ),
    (
        "settings.animate_last",
        "Animate the last move",
        "Animar la última jugada",
    ),
    ("settings.coordinates", "Coordinates", "Coordenadas"),
    ("settings.light", "Light squares", "Casillas claras"),
    ("settings.dark", "Dark squares", "Casillas oscuras"),
    ("settings.upload_pieces", "Upload 12 SVGs", "Subir 12 SVG"),
    ("settings.piece_set", "Piece set", "Juego de piezas"),
    ("settings.board_theme", "Board theme", "Tema del tablero"),
    (
        "settings.depth",
        "Analysis depth",
        "Profundidad de análisis",
    ),
    (
        "settings.engine_binary",
        "Engine binary (STOCKFISH_PATH)",
        "Binario del motor (STOCKFISH_PATH)",
    ),
    (
        "settings.no_engine",
        "No chess engine found. The installer ships Stockfish; if it is missing, install Stockfish and set STOCKFISH_PATH, or type the path to an engine here.",
        "No se encontró ningún motor de ajedrez. El instalador incluye Stockfish; si falta, instala Stockfish y define STOCKFISH_PATH, o escribe aquí la ruta de un motor.",
    ),
    (
        "settings.model_url",
        "Model URL (chat)",
        "URL del modelo (chat)",
    ),
    (
        "settings.threads",
        "Engine threads (0 = default)",
        "Hilos del motor (0 = predeterminado)",
    ),
    (
        "settings.hash",
        "Hash MB (0 = default)",
        "Hash MB (0 = predeterminado)",
    ),
    (
        "settings.syzygy",
        "Syzygy tablebase path",
        "Ruta de tablas Syzygy",
    ),
    (
        "settings.variant_engine",
        "Variant engine (Fairy-Stockfish)",
        "Motor de variantes (Fairy-Stockfish)",
    ),
    ("settings.configure", "Configure", "Configurar"),
    ("settings.remove", "Remove", "Quitar"),
    ("settings.name", "Name", "Nombre"),
    ("settings.path", "Path", "Ruta"),
    ("settings.previous", "Previous move", "Jugada anterior"),
    ("settings.next", "Next move", "Jugada siguiente"),
    ("settings.start", "Start", "Inicio"),
    ("settings.end", "End", "Fin"),
    ("settings.flip", "Flip board", "Girar tablero"),
    ("practice.practise", "Practise", "Practicar"),
    (
        "practice.use_analysis",
        "Use the game in Analysis",
        "Usar la partida del análisis",
    ),
    ("practice.restart", "Restart", "Reiniciar"),
    ("practice.stop", "Stop", "Detener"),
    ("home.accounts", "Accounts", "Cuentas"),
    ("home.link", "Link", "Vincular"),
    ("home.unlink", "Unlink", "Desvincular"),
    ("home.import_games", "Import games", "Importar partidas"),
    (
        "home.import_month",
        "Import latest month",
        "Importar el último mes",
    ),
    ("common.start", "Start", "Empezar"),
    ("common.save", "Save", "Guardar"),
    ("db.database", "Database", "Base de datos"),
    ("db.save_pgn", "Save PGN", "Guardar PGN"),
    (
        "home.local_hint",
        "Everything stays in this database. A player profile reads your games; nothing is uploaded.",
        "Todo se guarda en esta base de datos. El perfil lee tus partidas; no se sube nada.",
    ),
    (
        "home.no_games",
        "No games yet. Import a PGN from Workbench → Library.",
        "Aún no hay partidas: importa un PGN desde la pestaña Base de datos.",
    ),
    (
        "home.pick_player",
        "Pick a player to see the record and save it as your account.",
        "Elige un jugador para ver su historial y guardarlo como tu cuenta.",
    ),
    (
        "home.lichess_hint",
        "Public games work without a token. For private games, enter the name of an environment variable that holds your token, or keyring:service/account. The token itself is never stored.",
        "Las partidas públicas funcionan sin token. Para las privadas, indica el nombre de una variable de entorno con tu token, o keyring:servicio/cuenta. El token nunca se guarda.",
    ),
    (
        "home.chesscom_hint",
        "Uses the public Chess.com API; the newest monthly archive is imported.",
        "Usa la API pública de Chess.com; se importa el archivo mensual más reciente.",
    ),
    (
        "home.import_count",
        "Games to import (Lichess)",
        "Partidas a importar (Lichess)",
    ),
    ("analysis.current_board", "Current board", "Tablero actual"),
    (
        "analysis.classify_hint",
        "Classify the game to build the evaluation graph.",
        "Clasifica la partida para construir el gráfico de evaluación.",
    ),
    (
        "analysis.assistant_hint",
        "The assistant can analyse, play moves and draw arrows on this board.",
        "El asistente puede analizar, jugar jugadas y dibujar flechas en este tablero.",
    ),
    ("settings.engine", "Engine", "Motor"),
    (
        "settings.download_model",
        "Download model",
        "Descargar modelo",
    ),
    (
        "settings.redownload_model",
        "Re-download model",
        "Volver a descargar el modelo",
    ),
    (
        "settings.custom_sound_hint",
        "Custom sound file (named Move.ogg, Capture.ogg, …)",
        "Archivo de sonido propio (Move.ogg, Capture.ogg, …)",
    ),
    (
        "settings.engine_options_hint",
        "Empty values use the engine defaults; these override the global Hash/Threads for this engine.",
        "Los valores vacíos usan los predeterminados; estos anulan Hash/Hilos globales para este motor.",
    ),
    (
        "settings.keybind_hint",
        "Key names follow the browser: ArrowLeft, Home, End, or a single letter.",
        "Los nombres siguen al navegador: ArrowLeft, Home, End o una sola letra.",
    ),
    (
        "settings.piece_files_hint",
        "Name the files K.svg, Q.svg, R.svg, B.svg, N.svg, P.svg and lowercase for Black (or wK.svg / bK.svg).",
        "Nombra los archivos K.svg, Q.svg, R.svg, B.svg, N.svg, P.svg y en minúscula para negras (o wK.svg / bK.svg).",
    ),
    ("settings.scan_image", "Scan image", "Escanear imagen"),
    ("top.search_player", "Search player…", "Buscar jugador…"),
    (
        "db.paste_hint",
        "Paste one or more PGN games, or drop a .pgn file anywhere…",
        "Pega una o más partidas PGN, o suelta un archivo .pgn en cualquier lugar…",
    ),
    (
        "analysis.ask_hint",
        "Ask the assistant…",
        "Pregunta al asistente…",
    ),
    (
        "analysis.uci_hint",
        "UCI command, e.g. go depth 12",
        "Comando UCI, p. ej. go depth 12",
    ),
    ("board.promote", "Promote to", "Promocionar a"),
    ("board.moves", "Moves", "Jugadas"),
    ("board.material", "Material:", "Material:"),
    ("board.position", "Position (FEN)", "Posición (FEN)"),
    ("board.copy", "Copy", "Copiar"),
    (
        "board.tools",
        "Board look and PGN",
        "Aspecto del tablero y PGN",
    ),
    ("board.previous", "Previous", "Anterior"),
    ("board.next", "Next", "Siguiente"),
    ("board.flip", "Flip", "Girar"),
    (
        "board.resize",
        "Resize the board: drag, or use the arrow keys; double-click resets",
        "Cambiar el tamaño del tablero: arrastra o usa las flechas; doble clic restablece",
    ),
    ("board.eval", "Evaluation", "Evaluación"),
    ("board.theme", "Theme", "Tema"),
    ("board.pieces", "Pieces", "Piezas"),
    ("board.load", "Load", "Cargar"),
    ("board.load_pgn", "Load PGN", "Cargar PGN"),
    ("board.hide_pgn", "Hide PGN", "Ocultar PGN"),
    ("board.paste_pgn", "Paste PGN…", "Pegar PGN…"),
    ("board.fen_copied", "FEN copied", "FEN copiado"),
    ("board.title", "Board", "Tablero"),
    ("common.add", "Add", "Añadir"),
    ("common.close", "Close", "Cerrar"),
    ("common.create", "Create", "Crear"),
    ("common.delete", "Delete", "Eliminar"),
    ("common.import", "Import", "Importar"),
    ("common.pause", "Pause", "Pausa"),
    ("common.rename", "Rename", "Renombrar"),
    ("common.dismiss", "Dismiss", "Descartar"),
    (
        "notice.crashed",
        "The app stopped after an error. Reload the page to go on.",
        "La aplicación se detuvo por un error. Recarga la página para continuar.",
    ),
    (
        "notice.upgraded",
        "Database upgraded",
        "Base de datos actualizada",
    ),
    (
        "notice.upgraded_body",
        "Tabs from {n} older sessions were set aside, so you start with a fresh set of tabs.",
        "Las pestañas de {n} sesiones anteriores se guardaron aparte, así que empiezas con pestañas nuevas.",
    ),
    (
        "notice.upgraded_body_1",
        "Tabs from 1 older session were set aside, so you start with a fresh set of tabs.",
        "Las pestañas de 1 sesión anterior se guardaron aparte, así que empiezas con pestañas nuevas.",
    ),
    ("common.reset", "Reset", "Reiniciar"),
    ("common.white", "White", "Blancas"),
    ("common.black", "Black", "Negras"),
    ("analysis.ai_chat", "AI chat", "Chat con IA"),
    ("analysis.analyse", "Analyse", "Analizar"),
    ("analysis.clear_arrows", "Clear arrows", "Borrar flechas"),
    (
        "analysis.engine_console",
        "Engine console",
        "Consola del motor",
    ),
    ("analysis.explain", "Explain plan", "Explicar el plan"),
    ("analysis.panes", "Analysis panels", "Paneles de análisis"),
    ("analysis.notes", "Notes", "Notas"),
    (
        "analysis.open_openings",
        "Open in Openings",
        "Abrir en Aperturas",
    ),
    ("analysis.tools", "Tools", "Herramientas"),
    (
        "analysis.explorer_loading",
        "Looking up this position…",
        "Buscando esta posición…",
    ),
    (
        "analysis.explorer_empty",
        "No game in your database reaches this position.",
        "Ninguna partida de tu base de datos llega a esta posición.",
    ),
    (
        "analysis.explorer_empty_hint",
        "Go back a few moves, or import more games in the Library.",
        "Retrocede unas jugadas o importa más partidas en la Biblioteca.",
    ),
    ("analysis.explorer_move", "Move", "Jugada"),
    ("analysis.explorer_games", "Games", "Partidas"),
    (
        "analysis.explorer_wdl",
        "White / draw / Black",
        "Blancas / tablas / Negras",
    ),
    (
        "analysis.graph_hint",
        "Point at the graph to read a move; click to go there.",
        "Señala el gráfico para leer una jugada; haz clic para ir a ella.",
    ),
    (
        "analysis.keep_up",
        "Keep up to current move",
        "Seguir la jugada actual",
    ),
    ("analysis.save_moves", "Save moves", "Guardar jugadas"),
    ("analysis.tree", "Analysis tree", "Árbol de análisis"),
    ("analysis.annotation", "Annotation", "Anotación"),
    ("analysis.assistant", "Assistant", "Asistente"),
    ("analysis.board_editor", "Board editor", "Editor de tablero"),
    ("analysis.game_tags", "Game tags", "Etiquetas de la partida"),
    (
        "analysis.move_classification",
        "Move classification",
        "Clasificación de jugadas",
    ),
    ("analysis.tablebase", "Tablebase", "Tablas de finales"),
    (
        "analysis.comment_ph",
        "Comment for this ply…",
        "Comentario para esta jugada…",
    ),
    ("analysis.you_white", "You are White", "Juegas con blancas"),
    ("analysis.you_black", "You are Black", "Juegas con negras"),
    (
        "analysis.engine_thinking",
        "Engine thinking…",
        "El motor está pensando…",
    ),
    (
        "analysis.no_analysis",
        "no analysis yet",
        "aún sin análisis",
    ),
    ("db.save_tags", "Save tags", "Guardar etiquetas"),
    ("db.import_online", "Import online", "Importar en línea"),
    ("db.new_collection", "New collection…", "Nueva colección…"),
    ("db.new_name", "New name…", "Nuevo nombre…"),
    (
        "db.position_ph",
        "Search by position (FEN)…",
        "Buscar por posición (FEN)…",
    ),
    ("db.username", "Username", "Usuario"),
    ("db.hide_tags", "Hide tags", "Ocultar etiquetas"),
    ("db.edit_tags", "Edit tags", "Editar etiquetas"),
    ("editor.flip_files", "Flip files", "Girar columnas"),
    ("editor.flip_ranks", "Flip ranks", "Girar filas"),
    ("editor.rotate", "Rotate 180°", "Girar 180°"),
    ("editor.use_position", "Use position", "Usar posición"),
    ("openings.explore", "Explore", "Explorar"),
    ("openings.repertoire", "Repertoire", "Repertorio"),
    ("openings.training", "Training", "Entrenamiento"),
    (
        "openings.rep_name",
        "Repertoire name…",
        "Nombre del repertorio…",
    ),
    (
        "openings.rep_paste",
        "Paste a repertoire PGN (mainline and variations)…",
        "Pega un PGN de repertorio (línea principal y variaciones)…",
    ),
    ("openings.fen_ph", "FEN…", "FEN…"),
    (
        "openings.use_current",
        "Use the position currently on the analysis board",
        "Usar la posición del tablero de análisis",
    ),
    ("practice.new_game", "New game", "Nueva partida"),
    ("practice.next_card", "Next card", "Siguiente tarjeta"),
    ("practice.reveal", "Reveal", "Mostrar"),
    (
        "practice.filter",
        "Filter games by player or event…",
        "Filtrar por jugador o evento…",
    ),
    (
        "practice.start_fen",
        "Start FEN (empty = start)",
        "FEN inicial (vacío = inicio)",
    ),
    (
        "practice.start_fen_long",
        "Starting FEN (empty = start position)",
        "FEN inicial (vacío = posición inicial)",
    ),
    ("puzzles.next", "Next puzzle", "Siguiente puzzle"),
    ("puzzles.import_csv", "Import CSV", "Importar CSV"),
    (
        "puzzles.import",
        "Import puzzles (Lichess CSV)",
        "Importar puzzles (CSV de Lichess)",
    ),
    ("puzzles.recent", "Recent attempts", "Intentos recientes"),
    ("puzzles.retry", "Retry", "Reintentar"),
    ("puzzles.show_solution", "Show solution", "Mostrar solución"),
    ("puzzles.hide_solution", "Hide solution", "Ocultar solución"),
    ("tb.probe", "Probe", "Consultar"),
    ("settings.add_engine", "Add engine", "Añadir motor"),
    (
        "settings.reset_keybinds",
        "Reset keybinds",
        "Restablecer atajos",
    ),
    (
        "settings.vision_model",
        "Vision model (optional)",
        "Modelo de visión (opcional)",
    ),
    ("settings.depth_label", "Depth", "Profundidad"),
    (
        "home.use_account",
        "Use as my account",
        "Usar como mi cuenta",
    ),
    ("home.display_name", "Display name", "Nombre visible"),
    (
        "home.lichess_user",
        "Lichess username",
        "Usuario de Lichess",
    ),
    (
        "home.chesscom_user",
        "Chess.com username",
        "Usuario de Chess.com",
    ),
    (
        "home.token",
        "Token reference: env var name or keyring:service/account (optional)",
        "Referencia del token: variable de entorno o keyring:servicio/cuenta (opcional)",
    ),
    ("clock.base", "Base seconds", "Segundos base"),
    (
        "clock.increment",
        "Increment seconds",
        "Segundos de incremento",
    ),
    ("common.active", "Active", "Activo"),
    ("common.use", "Use", "Usar"),
    ("a11y.skip", "Skip to content", "Saltar al contenido"),
    ("ws.label", "Workspaces", "Espacios"),
    ("boards.label", "Boards", "Tableros"),
    (
        "boards.empty",
        "No stored boards yet",
        "Aún no hay tableros guardados",
    ),
    ("boards.new", "New board", "Nuevo tablero"),
    (
        "boards.set_target",
        "Set as AI target",
        "Fijar como objetivo de la IA",
    ),
    (
        "boards.target_badge",
        "The assistant is working on another board; click to open it",
        "El asistente trabaja en otro tablero; haz clic para abrirlo",
    ),
    ("boards.copy", "Copy", "Copiar"),
    ("boards.lock", "Lock", "Bloquear"),
    ("boards.unlock", "Unlock", "Desbloquear"),
    ("boards.move_to", "Move to…", "Mover a…"),
    ("boards.move", "Move", "Mover"),
    ("boards.chip_locked", "locked", "bloqueado"),
    ("boards.chip_target", "AI target", "objetivo de la IA"),
    ("boards.target_named", "AI → {board}", "IA → {board}"),
    (
        "boards.target_in",
        "AI → {board} · {workspace}",
        "IA → {board} · {workspace}",
    ),
    (
        "boards.keep_line",
        "Save line as board",
        "Guardar línea como tablero",
    ),
    ("boards.unsaved_title", "Unsaved line", "Línea sin guardar"),
    ("boards.copy_title", "{title} (copy)", "{title} (copia)"),
    ("boards.notes", "Board notes", "Notas del tablero"),
    ("boards.history", "History", "Historial"),
    (
        "boards.history_label",
        "Revisions of the open board",
        "Revisiones del tablero abierto",
    ),
    (
        "boards.history_empty",
        "No earlier revisions are kept for this board",
        "No se guardan revisiones anteriores de este tablero",
    ),
    ("boards.open_copy", "Open as copy", "Abrir como copia"),
    (
        "boards.revision_title",
        "{title} (r{revision})",
        "{title} (r{revision})",
    ),
    ("boards.actor_person", "You", "Tú"),
    ("boards.actor_assistant", "Assistant", "Asistente"),
    ("boards.actor_mcp", "MCP client", "Cliente MCP"),
    (
        "boards.not_saved",
        "“{title}” was not changed ({error}). Your line stays in this tab: save it as a board to keep it.",
        "«{title}» no cambió ({error}). Tu línea sigue en esta pestaña: guárdala como tablero para conservarla.",
    ),
    (
        "boards.locked_kept",
        "“{title}” is locked, so the move was not saved. Your line stays in this tab: save it as a board to keep it.",
        "«{title}» está bloqueado, así que la jugada no se guardó. Tu línea sigue en esta pestaña: guárdala como tablero para conservarla.",
    ),
    (
        "boards.left_position",
        "Another position is on the board, so “{title}” was left as it is. This line stays in this tab.",
        "Hay otra posición en el tablero, así que «{title}» quedó como estaba. Esta línea sigue en esta pestaña.",
    ),
    (
        "boards.no_server",
        "This workspace is not saved on the server yet",
        "Este espacio aún no está guardado en el servidor",
    ),
    (
        "boards.none_to_copy",
        "Open a board to copy it",
        "Abre un tablero para copiarlo",
    ),
    (
        "boards.none_open",
        "No board is open",
        "No hay ningún tablero abierto",
    ),
    (
        "boards.choose_target",
        "Choose a workspace to move the board to",
        "Elige el espacio al que mover el tablero",
    ),
    (
        "boards.already_here",
        "The board is already in this workspace",
        "El tablero ya está en este espacio",
    ),
    (
        "boards.target_gone",
        "That workspace is gone",
        "Ese espacio ya no existe",
    ),
    (
        "boards.target_busy",
        "That workspace is still being set up; try again",
        "Ese espacio aún se está preparando; inténtalo de nuevo",
    ),
    ("ws.rename", "Rename workspace", "Renombrar espacio"),
    ("ws.move_left", "Move left", "Mover a la izquierda"),
    ("ws.move_right", "Move right", "Mover a la derecha"),
    (
        "ws.move_left_label",
        "Move workspace left",
        "Mover el espacio a la izquierda",
    ),
    (
        "ws.move_right_label",
        "Move workspace right",
        "Mover el espacio a la derecha",
    ),
    ("ws.close", "Close tab", "Cerrar pestaña"),
    ("ws.new_tab", "New tab", "Nueva pestaña"),
    ("ws.open_as", "Open…", "Abrir…"),
    ("ws.menu", "Tab menu", "Menú de la pestaña"),
    ("ws.duplicate", "Duplicate", "Duplicar"),
    (
        "ws.close_others",
        "Close other tabs",
        "Cerrar las demás pestañas",
    ),
    ("ws.close_q", "Close this tab?", "¿Cerrar esta pestaña?"),
    (
        "ws.close_unsaved",
        "“{title}” has moves that are not in the Library.",
        "«{title}» tiene jugadas que no están en la biblioteca.",
    ),
    (
        "ws.save_close",
        "Save to the Library",
        "Guardar en la biblioteca",
    ),
    (
        "ws.discard_close",
        "Close without saving",
        "Cerrar sin guardar",
    ),
    ("ws.closed", "Closed workspaces", "Espacios cerrados"),
    (
        "ws.closed_none",
        "No closed workspace holds boards",
        "Ningún espacio cerrado tiene tableros",
    ),
    ("ws.reopen", "Reopen", "Reabrir"),
    ("ws.reopen_named", "Reopen {title}", "Reabrir {title}"),
    (
        "shell.approvals_waiting_1",
        "1 write waiting for approval",
        "1 cambio espera aprobación",
    ),
    (
        "shell.approvals_waiting",
        "{n} writes waiting for approval",
        "{n} cambios esperan aprobación",
    ),
    ("common.cancel", "Cancel", "Cancelar"),
    (
        "newtab.lede",
        "Choose what this tab becomes.",
        "Elige qué será esta pestaña.",
    ),
    ("newtab.analysis", "Analysis board", "Tablero de análisis"),
    (
        "newtab.analysis_sub",
        "Set up a position, play moves, ask the engine",
        "Prepara una posición, juega y consulta el motor",
    ),
    (
        "newtab.library_sub",
        "Your games and databases",
        "Tus partidas y bases de datos",
    ),
    (
        "newtab.openings_sub",
        "Explorer and repertoires",
        "Explorador y repertorios",
    ),
    (
        "newtab.puzzles_sub",
        "Tactics at your rating",
        "Táctica a tu nivel",
    ),
    ("newtab.review", "Review a game", "Revisar una partida"),
    (
        "colors.title",
        "Highlight and arrow colours",
        "Colores de resaltado y flechas",
    ),
    (
        "colors.hint",
        "Each look has its own; a colour you pick here is used in every look.",
        "Cada aspecto tiene los suyos; el color que elijas aquí se usa en todos.",
    ),
    ("colors.last", "Last move", "Última jugada"),
    ("colors.selected", "Selected square", "Casilla seleccionada"),
    ("colors.premove", "Premove", "Prejugada"),
    ("colors.check", "Check", "Jaque"),
    (
        "colors.arrow_green",
        "Arrow (no key held)",
        "Flecha (sin tecla)",
    ),
    ("colors.arrow_red", "Arrow with Shift", "Flecha con Mayús"),
    ("colors.arrow_blue", "Arrow with Alt", "Flecha con Alt"),
    ("colors.arrow_yellow", "Arrow with Ctrl", "Flecha con Ctrl"),
    (
        "colors.reset",
        "Use the look's colour",
        "Usar el color del aspecto",
    ),
    ("db.import_games", "Import games", "Importar partidas"),
    (
        "db.manage_section",
        "Databases and collections",
        "Bases de datos y colecciones",
    ),
    ("db.open_analysis", "Open in Analysis", "Abrir en Análisis"),
    (
        "db.preview_result",
        "{result}, {n} moves",
        "{result}, {n} jugadas",
    ),
    (
        "hub.puzzles_sub",
        "Your own mistakes first, then tactics at your rating",
        "Primero tus propios errores, luego táctica a tu nivel",
    ),
    (
        "hub.study_sub",
        "Chapters, notes on moves, and guess-the-move practice",
        "Capítulos, notas en las jugadas y práctica de adivinar la jugada",
    ),
    (
        "hub.practice_sub",
        "Play a position out against the engine",
        "Juega una posición contra el motor",
    ),
    (
        "hub.engines_sub",
        "Add engines and set their options",
        "Añade motores y ajusta sus opciones",
    ),
    (
        "hub.tournaments_sub",
        "Engine matches and round robins",
        "Partidas entre motores y torneos",
    ),
    (
        "hub.assistant_sub",
        "Ask the coach about a game or a position",
        "Pregunta al entrenador sobre una partida o posición",
    ),
    (
        "hub.compare_sub",
        "Two studies side by side: what changed",
        "Dos estudios lado a lado: qué cambió",
    ),
    (
        "hub.stats_sub",
        "Counts for the database you have open",
        "Cifras de la base de datos abierta",
    ),
    (
        "newtab.review_sub",
        "Accuracy and the moves that mattered",
        "Precisión y las jugadas importantes",
    ),
    ("you.title", "Your chess", "Tu ajedrez"),
    ("you.start", "Ready for a game?", "¿Listo para una partida?"),
    ("you.play", "Play a game", "Jugar una partida"),
    ("you.unfinished", "Unfinished game", "Partida sin terminar"),
    ("you.resume", "Resume game", "Continuar partida"),
    (
        "you.move_yours",
        "Move {n}. It is your turn.",
        "Jugada {n}. Es tu turno.",
    ),
    (
        "you.move_theirs",
        "Move {n}. Your opponent is to move.",
        "Jugada {n}. Mueve tu rival.",
    ),
    (
        "you.move_white",
        "Move {n}. White to move.",
        "Jugada {n}. Juegan Blancas.",
    ),
    (
        "you.move_black",
        "Move {n}. Black to move.",
        "Jugada {n}. Juegan Negras.",
    ),
    (
        "you.nobody",
        "Your games will show up here",
        "Aquí aparecerán tus partidas",
    ),
    (
        "you.nobody_sub",
        "After a game, press Review game. If your games are already in the Library, say which player you are.",
        "Al terminar una partida, pulsa Revisar partida. Si tus partidas ya están en la biblioteca, indica qué jugador eres.",
    ),
    ("you.who", "Choose your player", "Elegir tu jugador"),
    ("you.last", "Last game", "Última partida"),
    (
        "you.review_last",
        "Review last game",
        "Revisar la última partida",
    ),
    ("you.n_best_1", "1 best move", "1 mejor jugada"),
    ("you.n_best", "{n} best moves", "{n} mejores jugadas"),
    ("you.n_inaccuracy_1", "1 inaccuracy", "1 imprecisión"),
    ("you.n_inaccuracy", "{n} inaccuracies", "{n} imprecisiones"),
    ("you.n_mistake_1", "1 mistake", "1 error"),
    ("you.n_mistake", "{n} mistakes", "{n} errores"),
    ("you.n_blunder_1", "1 blunder", "1 error grave"),
    ("you.n_blunder", "{n} blunders", "{n} errores graves"),
    (
        "you.won_against",
        "You won against {name}.",
        "Ganaste a {name}.",
    ),
    (
        "you.lost_to",
        "You lost to {name}.",
        "Perdiste contra {name}.",
    ),
    (
        "you.drew_with",
        "You drew with {name}.",
        "Empataste con {name}.",
    ),
    (
        "you.unfinished_with",
        "Unfinished, against {name}.",
        "Sin terminar, contra {name}.",
    ),
    ("you.you", "You", "Tú"),
    ("you.accuracy", "Accuracy", "Precisión"),
    ("you.unreviewed", "Not reviewed yet.", "Aún sin revisar."),
    ("you.form", "Your results", "Tus resultados"),
    ("you.won", "won", "ganadas"),
    ("you.drawn", "drawn", "empatadas"),
    ("you.lost", "lost", "perdidas"),
    (
        "you.chart",
        "Accuracy in your last {n} reviewed games, oldest first. Average {mean}.",
        "Precisión en tus últimas {n} partidas revisadas, de la más antigua a la más reciente. Media {mean}.",
    ),
    (
        "you.chart_none",
        "Review two games to see how your accuracy changes.",
        "Revisa dos partidas para ver cómo cambia tu precisión.",
    ),
    ("you.study", "Study in progress", "Estudio en curso"),
    (
        "you.chapter",
        "Chapter {at} of {of}: {chapter}",
        "Capítulo {at} de {of}: {chapter}",
    ),
    (
        "you.study_open",
        "Continue the study",
        "Continuar el estudio",
    ),
    (
        "you.puzzles",
        "Puzzles from your games",
        "Puzzles de tus partidas",
    ),
    (
        "you.puzzle_from",
        "Your game against {name}",
        "Tu partida contra {name}",
    ),
    (
        "you.puzzle_ask",
        "You played {move}. Find a better move.",
        "Jugaste {move}. Encuentra una jugada mejor.",
    ),
    ("you.solve", "Solve", "Resolver"),
    (
        "you.wrong",
        "Not the engine's choice. Try again.",
        "No es la elección del motor. Inténtalo de nuevo.",
    ),
    (
        "you.found",
        "Yes, {move} was the move.",
        "Sí, {move} era la jugada.",
    ),
    (
        "you.shown",
        "The engine plays {move}.",
        "El motor juega {move}.",
    ),
    ("you.show", "Show the move", "Mostrar la jugada"),
    ("you.openings", "Your openings", "Tus aperturas"),
    ("you.opening", "Opening", "Apertura"),
    ("you.as", "Played as", "Con"),
    ("you.games", "Games", "Partidas"),
    ("you.score", "Score", "Puntuación"),
    ("you.results", "Results", "Resultados"),
    (
        "you.wdl",
        "{w} won, {d} drawn, {l} lost",
        "{w} ganadas, {d} empatadas, {l} perdidas",
    ),
    ("review.open", "Review game", "Revisar partida"),
    (
        "review.opening",
        "Opening the game…",
        "Abriendo la partida…",
    ),
    (
        "review.tab",
        "Review: {white} vs {black}",
        "Revisión: {white} contra {black}",
    ),
    ("review.tab_named", "Review: {title}", "Revisión: {title}"),
    ("review.side", "Review details", "Detalles de la revisión"),
    ("review.tab_overview", "Overview", "Resumen"),
    ("review.tab_ask", "Ask", "Preguntar"),
    ("review.pick", "Review a game", "Revisar una partida"),
    (
        "review.pick_sub",
        "The engine checks every move. You get both sides' accuracy, the moves that mattered, and what was better.",
        "El motor revisa cada jugada. Verás la precisión de ambos bandos, las jugadas importantes y qué era mejor.",
    ),
    ("review.library", "Open the Library", "Abrir la biblioteca"),
    (
        "review.loading",
        "Checking every move at depth {depth}. A long game can take a minute.",
        "Revisando cada jugada a profundidad {depth}. Una partida larga puede tardar un minuto.",
    ),
    (
        "review.failed",
        "The review could not run.",
        "No se pudo hacer la revisión.",
    ),
    ("review.retry", "Try again", "Reintentar"),
    ("review.settings", "Engine settings", "Ajustes del motor"),
    (
        "review.empty",
        "This game has no moves to review.",
        "Esta partida no tiene jugadas que revisar.",
    ),
    ("review.coach", "Coach", "Entrenador"),
    ("review.moments", "Key moments", "Momentos clave"),
    (
        "review.ai_title",
        "Ask about this game",
        "Pregunta sobre esta partida",
    ),
    (
        "review.accuracy_of",
        "{name}'s accuracy",
        "Precisión de {name}",
    ),
    ("review.ai_explain", "Explain {move}", "Explicar {move}"),
    (
        "review.ai_explain_pick",
        "Pick a move to explain it",
        "Elige una jugada para explicarla",
    ),
    (
        "review.ai_explain_shown",
        "Explain {move}.",
        "Explica {move}.",
    ),
    (
        "review.ai_explain_prompt",
        "In this game, {side} chose {move}. The engine calls it: {label}. {side}'s chance to win went from {before}% to {after}%. In a few sentences, explain what the move does and why it earns that verdict.",
        "En esta partida, {side} jugó {move}. El motor la califica: {label}. La probabilidad de ganar de {side} pasó del {before}% al {after}%. En pocas frases, explica qué hace la jugada y por qué merece esa calificación.",
    ),
    (
        "review.ai_explain_best",
        "The engine preferred {best}; say what that move achieves instead.",
        "El motor prefería {best}; di qué consigue esa jugada.",
    ),
    (
        "review.ai_context",
        "We are reviewing a game, {white} against {black}. The moves up to this position: {moves}",
        "Revisamos una partida, {white} contra {black}. Las jugadas hasta esta posición: {moves}",
    ),
    (
        "review.ai_ask_label",
        "Question about this position",
        "Pregunta sobre esta posición",
    ),
    (
        "review.ai_ask_placeholder",
        "Ask about this position…",
        "Pregunta sobre esta posición…",
    ),
    ("review.ai_ask", "Ask", "Preguntar"),
    (
        "review.ai_thinking",
        "The coach is thinking…",
        "El entrenador está pensando…",
    ),
    (
        "review.ai_empty",
        "the model sent no answer",
        "el modelo no respondió",
    ),
    (
        "review.ai_failed",
        "The coach could not answer: {error}. Check the model in Settings.",
        "El entrenador no pudo responder: {error}. Revisa el modelo en Ajustes.",
    ),
    (
        "review.turned",
        "The game turned on {move}: {side}'s winning chances fell from {from} to {to}.",
        "La partida cambió con {move}: las opciones de ganar de {side} bajaron de {from} a {to}.",
    ),
    (
        "review.no_errors",
        "Neither side made a serious mistake.",
        "Ningún bando cometió un error serio.",
    ),
    (
        "review.more_accurate",
        "{side} played more accurately, {a} to {b}.",
        "{side} jugó con más precisión: {a} frente a {b}.",
    ),
    (
        "review.even",
        "Both sides were about equally accurate, {a} and {b}.",
        "Ambos bandos tuvieron una precisión parecida: {a} y {b}.",
    ),
    (
        "review.start",
        "Start of the game",
        "Comienzo de la partida",
    ),
    (
        "review.fell",
        "{side}'s winning chances fell from {from} to {to}.",
        "Las opciones de ganar de {side} bajaron de {from} a {to}.",
    ),
    (
        "review.kept",
        "{side} has {to} winning chances.",
        "{side} tiene {to} de opciones de ganar.",
    ),
    (
        "review.engine_choice",
        "The engine's choice too.",
        "También la elección del motor.",
    ),
    ("review.best_was", "Best was {san}.", "Lo mejor era {san}."),
    (
        "review.try",
        "Move a piece to try your own line.",
        "Mueve una pieza para probar tu propia línea.",
    ),
    (
        "review.your_line",
        "Your line: {moves}",
        "Tu línea: {moves}",
    ),
    ("review.back", "Back to the game", "Volver a la partida"),
    ("review.label.best", "Best", "Mejor"),
    ("review.label.good", "Good", "Buena"),
    ("review.label.inaccuracy", "Inaccuracy", "Imprecisión"),
    ("review.label.mistake", "Mistake", "Error"),
    ("review.label.blunder", "Blunder", "Error grave"),
    ("review.moves", "Moves", "Jugadas"),
    (
        "review.graph",
        "White's winning chances through the game. Click to jump to a move.",
        "Opciones de ganar de las blancas durante la partida. Haz clic para ir a una jugada.",
    ),
    (
        "review.rule",
        "Labels follow Lichess: losing 10 points of winning chances is an inaccuracy, 20 a mistake, 30 a blunder.",
        "Las etiquetas siguen a Lichess: perder 10 puntos de opciones de ganar es una imprecisión, 20 un error y 30 un error grave.",
    ),
    ("review.first", "First move", "Primera jugada"),
    ("review.prev", "Previous move", "Jugada anterior"),
    ("review.next", "Next move", "Jugada siguiente"),
    ("review.last", "Last move", "Última jugada"),
    ("review.flip", "Flip", "Girar"),
    (
        "review.session_title",
        "Review: {white} – {black}",
        "Revisión: {white} – {black}",
    ),
    ("review.session", "Review", "Revisión"),
    ("cmd.label", "Command bar", "Barra de comandos"),
    ("cmd.hint", "Search or command", "Buscar o ejecutar"),
    (
        "cmd.placeholder",
        "Go to a page, run an action, or type a move (Nf3)",
        "Ve a una página, ejecuta una acción o escribe una jugada (Cf3)",
    ),
    ("cmd.none", "Nothing matches.", "Nada coincide."),
    ("cmd.go", "Go to", "Ir a"),
    ("cmd.action", "Action", "Acción"),
    ("cmd.play", "Play {move}", "Jugar {move}"),
    ("keys.title", "Keyboard shortcuts", "Atajos de teclado"),
    (
        "keys.command",
        "Command bar: pages, actions and moves typed as text",
        "Barra de comandos: páginas, acciones y jugadas escritas",
    ),
    ("keys.sheet", "This list", "Esta lista"),
    (
        "keys.step",
        "Previous and next move",
        "Jugada anterior y siguiente",
    ),
    (
        "keys.ends",
        "First and last move",
        "Primera y última jugada",
    ),
    ("keys.flip", "Flip the board", "Girar el tablero"),
    (
        "keys.cycle",
        "Next and previous tab (desktop app only: a browser keeps Ctrl+Tab)",
        "Pestaña siguiente y anterior (solo en la aplicación de escritorio: el navegador reserva Ctrl+Tab)",
    ),
    (
        "keys.position",
        "Tab by position (9 is the last)",
        "Pestaña por posición (9 es la última)",
    ),
    (
        "keys.rename",
        "Rename the focused tab",
        "Renombrar la pestaña enfocada",
    ),
    (
        "keys.escape",
        "Close a dialog or menu",
        "Cerrar un diálogo o menú",
    ),
    (
        "keys.mouse",
        "Tabs: double-click to rename, middle-click to close, drag to reorder, right-click for more. Board: right-drag draws arrows (Shift red, Alt blue, Ctrl yellow).",
        "Pestañas: doble clic para renombrar, clic central para cerrar, arrastra para ordenar, clic derecho para más. Tablero: arrastre con botón derecho dibuja flechas (Mayús rojo, Alt azul, Ctrl amarillo).",
    ),
    (
        "db.add_to_collection",
        "Add to collection…",
        "Añadir a colección…",
    ),
    ("db.date", "Date", "Fecha"),
    ("db.event", "Event", "Evento"),
    ("db.move", "Move", "Jugada"),
    ("db.sort_date", "Game date", "Fecha de partida"),
    ("db.sort_oldest", "Oldest", "Más antiguas"),
    ("db.sort_longest", "Longest", "Más largas"),
    ("db.sort_newest", "Newest", "Más recientes"),
    ("db.event_filter", "Event: {event}", "Evento: {event}"),
    ("db.clear", "clear", "quitar"),
    (
        "db.file_games_1",
        "{name} · {n} game",
        "{name} · {n} partida",
    ),
    (
        "db.file_games",
        "{name} · {n} games",
        "{name} · {n} partidas",
    ),
    ("db.site", "Site", "Lugar"),
    ("db.round", "Round", "Ronda"),
    ("db.white_elo", "White Elo", "Elo de blancas"),
    ("db.black_elo", "Black Elo", "Elo de negras"),
    ("db.time_control", "Time control", "Ritmo de juego"),
    ("db.more", "Show more games", "Mostrar más partidas"),
    (
        "db.shown",
        "{shown} of {total} games shown",
        "{shown} de {total} partidas mostradas",
    ),
    ("editor.castling", "Castling", "Enroque"),
    ("editor.en_passant", "En passant", "Al paso"),
    ("editor.close", "Close editor", "Cerrar editor"),
    ("editor.turn", "Turn", "Turno"),
    ("analysis.add_line_to", "Add line to…", "Añadir línea a…"),
    ("analysis.edit_position", "Edit position", "Editar posición"),
    ("analysis.close_panel", "Close panel", "Cerrar panel"),
    (
        "analysis.prompt_analyse",
        "Analyse this position.",
        "Analiza esta posición.",
    ),
    (
        "analysis.prompt_plan",
        "Explain the plan and draw the key idea with arrows.",
        "Explica el plan y dibuja la idea clave con flechas.",
    ),
    (
        "analysis.paste_saved",
        "The annotated game was added to the Library and opened.",
        "La partida anotada se añadió a la Biblioteca y se abrió.",
    ),
    (
        "analysis.paste_no_game",
        "The pasted text holds no game.",
        "El texto pegado no contiene ninguna partida.",
    ),
    ("analysis.c960", "Chess960 start", "Inicio de Chess960"),
    ("analysis.c960_number", "Number (0-959)", "Número (0-959)"),
    ("analysis.c960_random", "Random", "Al azar"),
    ("analysis.c960_start", "Set up", "Colocar"),
    ("analysis.c960_title", "Chess960 #{n}", "Chess960 n.º {n}"),
    ("analysis.depth", "depth {n}", "profundidad {n}"),
    ("analysis.cloud", "Cloud {score}", "Nube {score}"),
    (
        "analysis.cloud_depth",
        "depth {depth} · {knodes} knodes",
        "profundidad {depth} · {knodes} knodos",
    ),
    ("analysis.best", "Best: {move}", "Mejor: {move}"),
    ("analysis.nodes", "{n} nodes", "{n} nodos"),
    ("analysis.console_stopped", "stopped", "detenido"),
    (
        "api.request_failed",
        "The request failed (HTTP {status}).",
        "La solicitud falló (HTTP {status}).",
    ),
    (
        "api.no_line",
        "The engine returned no line.",
        "El motor no devolvió ninguna línea.",
    ),
    (
        "api.database_switched",
        "Another database was opened in another window, so nothing was changed. Open the game again from the Library.",
        "Se abrió otra base de datos en otra ventana, así que no se cambió nada. Vuelve a abrir la partida desde la Biblioteca.",
    ),
    (
        "api.switch_during_reply",
        "The Assistant is writing a reply. Wait for it, or stop it, then switch databases.",
        "El Asistente está escribiendo una respuesta. Espera a que termine, o detenla, y luego cambia de base de datos.",
    ),
    (
        "analysis.report_accuracy",
        "White {white}% · Black {black}%",
        "Blancas {white}% · Negras {black}%",
    ),
    (
        "analysis.report_lichess",
        "Lichess — inaccuracies {inaccuracies} · mistakes {mistakes} · blunders {blunders}",
        "Lichess — imprecisiones {inaccuracies} · errores {mistakes} · errores graves {blunders}",
    ),
    (
        "analysis.report_expected",
        "Expected points — inaccuracies {inaccuracies} · mistakes {mistakes} · blunders {blunders}",
        "Puntos esperados — imprecisiones {inaccuracies} · errores {mistakes} · errores graves {blunders}",
    ),
    ("openings.lichess", "Lichess (online)", "Lichess (en línea)"),
    ("openings.masters", "Masters (online)", "Masters (en línea)"),
    ("openings.local", "Local games", "Partidas locales"),
    (
        "openings.no_due",
        "No cards due right now.",
        "No hay tarjetas pendientes.",
    ),
    (
        "openings.rep_training",
        "Repertoire training",
        "Entrenamiento de repertorio",
    ),
    (
        "openings.correct_1",
        "Correct — next review in 1 day",
        "Correcto — próximo repaso en 1 día",
    ),
    (
        "openings.correct",
        "Correct — next review in {n} days",
        "Correcto — próximo repaso en {n} días",
    ),
    (
        "openings.wrong",
        "Wrong — expected {san}",
        "Incorrecto — se esperaba {san}",
    ),
    (
        "openings.play_white",
        "Play White's move",
        "Juega la jugada de las blancas",
    ),
    (
        "openings.play_black",
        "Play Black's move",
        "Juega la jugada de las negras",
    ),
    (
        "openings.rep_row",
        "{name} · {color} · {cards} cards · {due} due",
        "{name} · {color} · {cards} tarjetas · {due} pendientes",
    ),
    (
        "openings.card_stats",
        "ease {ease} · {reviews} reviews · {lapses} lapses",
        "facilidad {ease} · {reviews} repasos · {lapses} fallos",
    ),
    (
        "practice.choose_game",
        "Choose a game…",
        "Elige una partida…",
    ),
    ("practice.play_white", "Play White", "Jugar con blancas"),
    ("practice.play_black", "Play Black", "Jugar con negras"),
    (
        "practice.finished",
        "Game over: {reason}",
        "Partida terminada: {reason}",
    ),
    (
        "practice.engine_illegal",
        "The engine returned an illegal move.",
        "El motor devolvió una jugada ilegal.",
    ),
    (
        "practice.new_analysis_tab",
        "New analysis",
        "Nuevo análisis",
    ),
    ("puzzles.any_theme", "Any theme", "Cualquier tema"),
    (
        "puzzles.correct",
        "Correct — keep going.",
        "Correcto, sigue.",
    ),
    ("puzzles.solved", "Solved!", "¡Resuelto!"),
    (
        "puzzles.solved_rating",
        "Solved! Rating {before} → {after}",
        "¡Resuelto! Puntuación {before} → {after}",
    ),
    (
        "puzzles.wrong",
        "Not the puzzle move. Solution: {line}",
        "No es la jugada del puzzle. Solución: {line}",
    ),
    ("puzzles.mine", "From your games", "De tus partidas"),
    ("puzzles.library", "Puzzle library", "Biblioteca de puzzles"),
    ("puzzles.hint", "Hint", "Pista"),
    (
        "puzzles.mine_all_done",
        "That was the last one from your games. Review another game for more.",
        "Era el último de tus partidas. Revisa otra partida para conseguir más.",
    ),
    (
        "puzzles.start",
        "Pick a theme and a rating, then press Next puzzle.",
        "Elige un tema y una puntuación y pulsa Siguiente puzzle.",
    ),
    ("puzzles.skip", "Skip", "Saltar"),
    ("puzzles.theme", "Theme", "Tema"),
    (
        "puzzles.your_rating",
        "puzzle rating",
        "puntuación de puzzles",
    ),
    ("puzzles.in_a_row", "solved in a row", "resueltos seguidos"),
    ("puzzles.att_solved", "solved", "resuelto"),
    ("puzzles.att_failed", "failed", "fallado"),
    (
        "puzzles.mine_loading",
        "Looking through your reviewed games…",
        "Revisando tus partidas analizadas…",
    ),
    (
        "puzzles.mine_none",
        "No puzzles from your games right now.",
        "Ahora no hay puzzles de tus partidas.",
    ),
    (
        "puzzles.mine_none_sub",
        "Review a game: each move where you lost ground becomes a puzzle here.",
        "Revisa una partida: cada jugada en la que perdiste ventaja se convierte aquí en un puzzle.",
    ),
    (
        "puzzles.mine_left",
        "{n} left from your games.",
        "Quedan {n} de tus partidas.",
    ),
    ("puzzles.puzzle", "Puzzle", "Puzzle"),
    (
        "puzzles.title",
        "Puzzle {id} · {rating}",
        "Puzzle {id} · {rating}",
    ),
    (
        "puzzles.lichess_rating",
        "Puzzle {id} · Lichess rating {rating}",
        "Puzzle {id} · puntuación Lichess {rating}",
    ),
    ("settings.engine_name", "Engine name", "Nombre del motor"),
    ("settings.hash_mb", "Hash (MB)", "Hash (MB)"),
    ("settings.threads_label", "Threads", "Hilos"),
    ("settings.test_engine", "Test engine", "Probar motor"),
    ("settings.testing", "Testing…", "Probando…"),
    (
        "home.choose_player",
        "Choose a player…",
        "Elige un jugador…",
    ),
    (
        "home.record",
        "{wins}W · {draws}D · {losses}L",
        "{wins}G · {draws}T · {losses}P",
    ),
    (
        "home.score",
        "{pct}% score · {games}",
        "{pct}% de puntuación · {games}",
    ),
    (
        "home.sides",
        "{white} as White · {black} as Black · {unfinished} unfinished",
        "{white} con blancas · {black} con negras · {unfinished} sin terminar",
    ),
    (
        "home.rating",
        "{rating} blitz/rapid",
        "{rating} blitz/rápidas",
    ),
    (
        "clock.white_flag",
        "White flag fell",
        "Bandera blanca caída",
    ),
    ("clock.black_flag", "Black flag fell", "Bandera negra caída"),
    ("tb.win", "Win", "Victoria"),
    ("tb.loss", "Loss", "Derrota"),
    ("tb.pieces", "{wdl} · {n} pieces", "{wdl} · {n} piezas"),
    ("tb.best", "best: {move}", "mejor: {move}"),
    ("tb.tables", "tables: {path}", "tablas: {path}"),
    (
        "tb.cursed",
        "Cursed win (50-move)",
        "Victoria maldita (50 jugadas)",
    ),
    (
        "tb.blessed",
        "Blessed loss (50-move)",
        "Derrota bendecida (50 jugadas)",
    ),
    ("theme.look", "Match the look", "Según el aspecto"),
    ("theme.green", "Green", "Verde"),
    ("settings.look", "Look", "Aspecto"),
    ("look.deep", "Deep water (dark)", "Aguas profundas (oscuro)"),
    ("look.hall", "Hall (light)", "Sala (claro)"),
    ("look.hall_dark", "Hall (dark)", "Sala (oscuro)"),
    (
        "look.informator",
        "Informator (print)",
        "Informator (impreso)",
    ),
    ("theme.brown", "Brown", "Marrón"),
    ("theme.blue", "Blue", "Azul"),
    ("board.load_fen_ph", "Load FEN…", "Cargar FEN…"),
    (
        "board.paste_pgn_ph",
        "Paste a game or position: PGN, SAN or UCI moves, a UCI position command, FEN, X-FEN, Shredder-FEN or EPD…",
        "Pega una partida o posición: PGN, jugadas SAN o UCI, un comando position de UCI, FEN, X-FEN, Shredder-FEN o EPD…",
    ),
    ("board.white_lost", "White lost", "Blancas perdieron"),
    ("board.black_lost", "Black lost", "Negras perdieron"),
    ("board.label", "Chess board", "Tablero de ajedrez"),
    ("board.empty", "empty", "vacía"),
    ("board.drop", "Drop a {piece}", "Soltar: {piece}"),
    ("board.white_king", "white king", "rey blanco"),
    ("board.white_queen", "white queen", "dama blanca"),
    ("board.white_rook", "white rook", "torre blanca"),
    ("board.white_bishop", "white bishop", "alfil blanco"),
    ("board.white_knight", "white knight", "caballo blanco"),
    ("board.white_pawn", "white pawn", "peón blanco"),
    ("board.black_king", "black king", "rey negro"),
    ("board.black_queen", "black queen", "dama negra"),
    ("board.black_rook", "black rook", "torre negra"),
    ("board.black_bishop", "black bishop", "alfil negro"),
    ("board.black_knight", "black knight", "caballo negro"),
    ("board.black_pawn", "black pawn", "peón negro"),
    ("board.copy_as", "Copy as", "Copiar como"),
    (
        "board.copied_as",
        "Copied as {format}",
        "Copiado como {format}",
    ),
    ("board.fmt_fen", "FEN", "FEN"),
    ("board.fmt_shredder", "Shredder-FEN", "Shredder-FEN"),
    ("board.fmt_epd", "EPD", "EPD"),
    ("board.fmt_pgn", "PGN", "PGN"),
    ("board.fmt_san", "SAN moves", "Jugadas SAN"),
    ("board.fmt_uci", "UCI moves", "Jugadas UCI"),
    (
        "board.fmt_uci960",
        "UCI moves, Chess960 castling",
        "Jugadas UCI, enroque de Chess960",
    ),
    (
        "board.fmt_position",
        "UCI position command",
        "Comando position de UCI",
    ),
    (
        "status.m00",
        "added to collection",
        "añadido a la colección",
    ),
    ("status.m01", "annotation saved", "anotación guardada"),
    (
        "status.m02",
        "asking Lichess cloud…",
        "consultando la nube de Lichess…",
    ),
    (
        "status.m03",
        "choose a repertoire first",
        "elige un repertorio primero",
    ),
    (
        "status.m04",
        "choose two engines first",
        "elige dos motores primero",
    ),
    (
        "status.m05",
        "classify the game first",
        "clasifica la partida primero",
    ),
    ("status.m06", "collection deleted", "colección eliminada"),
    ("status.m07", "collection renamed", "colección renombrada"),
    (
        "status.m09",
        "finished — no legal moves",
        "terminado: sin jugadas legales",
    ),
    ("status.m10", "game deleted", "partida eliminada"),
    ("status.m11", "importing…", "importando…"),
    ("status.m12", "line deleted", "línea eliminada"),
    (
        "status.m13",
        "no cloud evaluation for this position",
        "no hay evaluación en la nube para esta posición",
    ),
    (
        "status.m14",
        "no position on the board",
        "no hay posición en el tablero",
    ),
    (
        "status.m15",
        "no puzzles installed",
        "no hay puzzles instalados",
    ),
    (
        "status.m16",
        "open a game first",
        "abre una partida primero",
    ),
    ("status.m17", "paused", "en pausa"),
    ("status.m19", "position search", "búsqueda por posición"),
    ("status.m20", "probing…", "consultando…"),
    ("status.m22", "report exported", "informe exportado"),
    ("status.m23", "saved", "guardado"),
    (
        "status.settings_unloaded",
        "Settings could not be loaded, so changes are not saved. Reload the app to try again.",
        "No se pudieron cargar los ajustes, así que los cambios no se guardan. Recarga la aplicación para intentarlo de nuevo.",
    ),
    (
        "status.session_save_failed",
        "Your open boards could not be saved to the app; this browser still has them.",
        "No se pudieron guardar tus tableros abiertos en la aplicación; este navegador aún los tiene.",
    ),
    (
        "status.session_unloaded",
        "Your open boards could not be restored. They are kept as they were, and this visit's boards are not saved. Reload the app to try again.",
        "No se pudieron restaurar tus tableros abiertos. Se conservan como estaban y los de esta visita no se guardan. Recarga la aplicación para intentarlo de nuevo.",
    ),
    (
        "status.m24",
        "select a move first",
        "selecciona una jugada primero",
    ),
    (
        "status.m25",
        "select a move in the tree first",
        "selecciona una jugada en el árbol primero",
    ),
    (
        "status.m26",
        "select a variation first",
        "selecciona una variante primero",
    ),
    ("status.m27", "starting…", "empezando…"),
    ("status.m28", "tags saved", "etiquetas guardadas"),
    ("status.m29", "tree saved", "árbol guardado"),
    (
        "status.m30",
        "variant preview: board navigation is unavailable",
        "vista previa de variante: la navegación del tablero no está disponible",
    ),
    ("status.m31", "variation promoted", "variante promovida"),
    (
        "status.m32",
        "writing annotations…",
        "escribiendo anotaciones…",
    ),
    (
        "status.d01",
        "collection '{name}' created",
        "colección '{name}' creada",
    ),
    ("status.d02", "database: {name}", "base de datos: {name}"),
    (
        "status.d03",
        "database '{name}' ready",
        "base de datos '{name}' lista",
    ),
    (
        "status.d04",
        "variant {variant}: imported, preview only",
        "variante {variant}: importada, solo vista previa",
    ),
    (
        "status.d05",
        "imported {n} game(s)",
        "{n} partida(s) importada(s)",
    ),
    (
        "status.d05_skipped",
        "imported {n} game(s), skipped {skipped} that could not be read: {problems}",
        "{n} partida(s) importada(s), {skipped} omitida(s) por no poder leerse: {problems}",
    ),
    ("status.d06", "{name} is empty", "{name} está vacío"),
    ("status.d08", "{name}: {error}", "{name}: {error}"),
    (
        "status.file_unreadable",
        "could not read {name}",
        "no se pudo leer {name}",
    ),
    (
        "status.d09",
        "imported {n} game(s) from {provider}, skipped {skipped} unsupported",
        "{n} partida(s) importada(s) desde {provider}, {skipped} no compatibles omitidas",
    ),
    (
        "status.d10",
        "imported {n} game(s) from {source}",
        "{n} partida(s) importada(s) desde {source}",
    ),
    (
        "status.d10_skipped",
        "imported {n} game(s) from {source}, skipped {skipped} that could not be read: {problems}",
        "{n} partida(s) importada(s) desde {source}, {skipped} omitida(s) por no poder leerse: {problems}",
    ),
    (
        "status.d11",
        "added {n} card(s) to the repertoire",
        "{n} tarjeta(s) añadida(s) al repertorio",
    ),
    (
        "status.d12",
        "kept {ply} move(s)",
        "{ply} jugada(s) conservada(s)",
    ),
    (
        "status.d13",
        "added {n} card(s) from the whole game",
        "{n} tarjeta(s) añadida(s) de toda la partida",
    ),
    (
        "status.d14",
        "cloud eval at depth {depth}",
        "evaluación en la nube a profundidad {depth}",
    ),
    (
        "status.d15",
        "annotated {written} move(s)",
        "{written} jugada(s) anotada(s)",
    ),
    (
        "status.d16",
        "repertoire '{name}' created",
        "repertorio '{name}' creado",
    ),
    (
        "status.d17",
        "imported {n} repertoire card(s)",
        "{n} tarjeta(s) de repertorio importada(s)",
    ),
    (
        "status.d18",
        "imported {n} puzzles",
        "{n} puzzles importados",
    ),
    (
        "status.d19",
        "linking {provider}…",
        "vinculando {provider}…",
    ),
    ("status.d20", "linked {provider}", "{provider} vinculado"),
    (
        "status.d21",
        "unlinked {provider}",
        "{provider} desvinculado",
    ),
    (
        "status.d22",
        "importing from {provider}…",
        "importando desde {provider}…",
    ),
    (
        "status.d25",
        "finished — {result} ({over})",
        "terminado — {result} ({over})",
    ),
    (
        "status.d27",
        "Finished — {hits} of {total} moves matched",
        "Terminado — {hits} de {total} jugadas acertadas",
    ),
    (
        "status.d28",
        "Correct — {remaining} moves to go",
        "Correcto — quedan {remaining} jugadas",
    ),
    (
        "status.d29",
        "The game move is {next}",
        "La jugada de la partida es {next}",
    ),
    ("status.d31", "uploaded {name}", "{name} subido"),
    (
        "status.d32",
        "downloading model (about 100 MB)…",
        "descargando modelo (unos 100 MB)…",
    ),
    (
        "status.d33",
        "vision model installed",
        "modelo de visión instalado",
    ),
    (
        "status.d34",
        "recognizing board…",
        "reconociendo el tablero…",
    ),
    (
        "status.d35",
        "{n} pieces detected · confidence {pct}%",
        "{n} piezas detectadas · confianza {pct}%",
    ),
    (
        "status.d36",
        "name the set first",
        "ponle nombre al conjunto primero",
    ),
    (
        "status.d37",
        "reading {total} file(s)…",
        "leyendo {total} archivo(s)…",
    ),
    (
        "status.d38",
        "missing pieces: {list}",
        "piezas faltantes: {list}",
    ),
    ("status.d39", "deleted {name}", "{name} eliminado"),
    (
        "status.d40",
        "Play the game's move — {n} to go",
        "Juega la jugada de la partida — quedan {n}",
    ),
    (
        "status.d41",
        "Not the game move — the game played {mv}",
        "No es la jugada de la partida — se jugó {mv}",
    ),
    (
        "account.enter_user",
        "enter a username first",
        "introduce un nombre de usuario primero",
    ),
    (
        "practice.choose_game_first",
        "choose a game first",
        "elige una partida primero",
    ),
    (
        "practice.no_moves",
        "that game has no moves",
        "esa partida no tiene jugadas",
    ),
    ("practice.white_engine", "White: {name}", "Blancas: {name}"),
    ("practice.black_engine", "Black: {name}", "Negras: {name}"),
    (
        "practice.move_of",
        "Move {n} / {total}",
        "Jugada {n} / {total}",
    ),
    (
        "practice.tally",
        "{hits} correct · {misses} missed",
        "{hits} acertadas · {misses} falladas",
    ),
    ("practice.moves_1", "1 move", "1 jugada"),
    ("practice.moves", "{n} moves", "{n} jugadas"),
    ("practice.result", "result {result}", "resultado {result}"),
    ("practice.over_checkmate", "checkmate", "jaque mate"),
    ("practice.over_stalemate", "stalemate", "rey ahogado"),
    (
        "practice.over_fivefold",
        "fivefold repetition",
        "quíntuple repetición",
    ),
    (
        "practice.over_seventy_five",
        "75-move rule",
        "regla de las 75 jugadas",
    ),
    ("practice.over_dead", "dead position", "posición muerta"),
    ("assistant.sessions", "Sessions", "Sesiones"),
    ("assistant.new_chat", "New chat", "Nuevo chat"),
    (
        "assistant.no_sessions",
        "No conversations yet",
        "Aún no hay conversaciones",
    ),
    ("assistant.board", "Board", "Tablero"),
    ("assistant.chat", "Chat", "Chat"),
    (
        "assistant.no_turns",
        "No messages yet. Ask about this position to get started.",
        "Aún no hay mensajes. Pregunta sobre esta posición para empezar.",
    ),
    ("assistant.sending", "Thinking…", "Pensando…"),
    ("assistant.send", "Send", "Enviar"),
    ("assistant.temperature", "Temperature", "Temperatura"),
    ("assistant.model", "Model", "Modelo"),
    ("assistant.stop", "Stop", "Detener"),
    ("assistant.steer", "Add to answer", "Añadir a la respuesta"),
    ("assistant.steer_queued", "queued", "en cola"),
    (
        "assistant.steer_read",
        "read by the assistant",
        "leído por el asistente",
    ),
    (
        "assistant.steer_failed",
        "The reply ended before your message reached it. It is still in the box: send it as a new message.",
        "La respuesta terminó antes de que llegara tu mensaje. Sigue en el cuadro: envíalo como un mensaje nuevo.",
    ),
    ("assistant.context", "Context", "Contexto"),
    ("assistant.replay", "Replay", "Reproducir"),
    (
        "assistant.replay_identical",
        "replay · identical",
        "repetición · idéntica",
    ),
    (
        "assistant.replay_differs",
        "replay · differs",
        "repetición · difiere",
    ),
    (
        "assistant.replay_failed",
        "replay · failed",
        "repetición · falló",
    ),
    (
        "assistant.image_unreadable",
        "could not read {name}",
        "no se pudo leer {name}",
    ),
    ("assistant.canonical", "Canonical prompt", "Prompt canónico"),
    (
        "assistant.legacy_context",
        "Saved context data. The full prompt was not stored for this older turn.",
        "Datos de contexto guardados. El prompt completo no se guardó para este turno antiguo.",
    ),
    ("assistant.sent", "Sent", "Enviado"),
    ("assistant.live", "Live", "En vivo"),
    (
        "assistant.sent_hint",
        "the context that was sent",
        "el contexto que se envió",
    ),
    (
        "assistant.live_hint",
        "rebuilt for this position",
        "reconstruido para esta posición",
    ),
    (
        "assistant.board_changed",
        "The board has changed since this context was sent",
        "El tablero ha cambiado desde que se envió este contexto",
    ),
    ("approvals.title", "Approvals", "Aprobaciones"),
    (
        "approvals.empty",
        "Nothing is waiting for you",
        "No hay nada pendiente",
    ),
    ("approvals.approve", "Approve", "Aprobar"),
    ("approvals.deny", "Deny", "Rechazar"),
    ("approvals.refresh", "Refresh", "Actualizar"),
    ("approvals.approve_all", "Approve all", "Aprobar todo"),
    ("approvals.auto", "Never ask for:", "No preguntar por:"),
    ("approvals.history", "History", "Historial"),
    (
        "approvals.applied",
        "applied · {summary}",
        "aplicado · {summary}",
    ),
    (
        "approvals.refused",
        "refused · {summary}",
        "rechazado · {summary}",
    ),
    (
        "approvals.unanswered_one",
        "1 approval could not be answered",
        "No se pudo responder 1 aprobación",
    ),
    (
        "approvals.unanswered_many",
        "{n} approvals could not be answered",
        "No se pudieron responder {n} aprobaciones",
    ),
    (
        "approvals.history_empty",
        "Nothing has been asked or answered yet.",
        "Todavía no se ha pedido ni respondido nada.",
    ),
    ("approvals.origin_in_app", "Assistant", "Asistente"),
    ("approvals.origin_mcp", "MCP agent", "Agente MCP"),
    ("approvals.origin_person", "You", "Tú"),
    ("approvals.did_created", "asked to run", "pidió ejecutar"),
    ("approvals.did_approved", "approved", "aprobado"),
    ("approvals.did_denied", "denied", "rechazado"),
    ("approvals.did_expired", "expired", "caducado"),
    (
        "approvals.did_provider_add",
        "provider added",
        "proveedor añadido",
    ),
    (
        "approvals.did_provider_delete",
        "provider removed",
        "proveedor eliminado",
    ),
    ("assistant.reasoning", "Reasoning", "Razonamiento"),
    (
        "assistant.expand_reasoning",
        "Expand reasoning",
        "Expandir razonamiento",
    ),
    (
        "assistant.no_context",
        "ctx — · no context yet",
        "ctx — · aún sin contexto",
    ),
    (
        "assistant.placeholder",
        "Ask about this position…",
        "Pregunta sobre esta posición…",
    ),
    (
        "assistant.composer_hint",
        "Enter sends · Shift+Enter adds a line",
        "Enter envía · Mayús+Enter añade una línea",
    ),
    (
        "assistant.no_session",
        "No conversation selected.",
        "Ninguna conversación seleccionada.",
    ),
    (
        "assistant.search",
        "Search conversations",
        "Buscar conversaciones",
    ),
    ("assistant.archive", "Archive", "Archivar"),
    ("assistant.archived", "Archived", "Archivadas"),
    ("assistant.restore", "Restore", "Restaurar"),
    ("assistant.delete", "Delete", "Eliminar"),
    (
        "assistant.delete_confirm",
        "Delete “{title}” for good? Its messages and stored replies go with it. Games it started stay in Play. This cannot be undone.",
        "¿Eliminar «{title}» para siempre? Se eliminan con ella sus mensajes y respuestas guardadas. Las partidas que empezó siguen en Jugar. No se puede deshacer.",
    ),
    (
        "assistant.no_archived",
        "No archived conversations.",
        "No hay conversaciones archivadas.",
    ),
    (
        "assistant.pin",
        "Open in its own tab",
        "Abrir en su propia pestaña",
    ),
    ("assistant.model_auto", "session default", "por defecto"),
    (
        "assistant.attach_fen",
        "Attach position",
        "Adjuntar posición",
    ),
    ("assistant.attach_pgn", "Attach PGN", "Adjuntar PGN"),
    (
        "assistant.remove_attachment",
        "Remove attachment",
        "Quitar adjunto",
    ),
    (
        "assistant.no_position",
        "Paste a FEN first, or open a board",
        "Pega una FEN primero, o abre un tablero",
    ),
    (
        "assistant.no_provider",
        "Choose a provider or KnightLM (LAMU), or set Model URL (chat) in Settings.",
        "Elige un proveedor o KnightLM (LAMU), o indica la URL del modelo (chat) en Ajustes.",
    ),
    (
        "assistant.context_too_large",
        "That prompt is larger than the model's window. Drop an attachment or shorten it.",
        "Ese mensaje es más grande que la ventana del modelo. Quita un adjunto o acórtalo.",
    ),
    (
        "assistant.locked_board",
        "That board is locked, so the assistant cannot change it. Unlock it, or ask it to work on a copy.",
        "Ese tablero está bloqueado, así que el asistente no puede cambiarlo. Desbloquéalo o pídele que trabaje sobre una copia.",
    ),
    ("assistant.regenerate", "Regenerate", "Regenerar"),
    (
        "assistant.cmd_analyse",
        "analyse the current position",
        "analizar la posición actual",
    ),
    (
        "assistant.cmd_plan",
        "suggest a plan for both sides",
        "sugerir un plan para ambos bandos",
    ),
    (
        "assistant.cmd_blunder",
        "find the mistakes in this game",
        "encontrar los errores de esta partida",
    ),
    (
        "assistant.cmd_explain",
        "explain this position to a beginner",
        "explicar esta posición a un principiante",
    ),
    (
        "assistant.cmd_drills",
        "suggest practice from this position",
        "sugerir ejercicios desde esta posición",
    ),
    (
        "assistant.prompt_analyse",
        "Analyse this position: material, pawn structure, the three most forcing moves.",
        "Analiza esta posición: material, estructura de peones y las tres jugadas más forzadas.",
    ),
    (
        "assistant.prompt_plan",
        "What is each side's plan here, and what should I do next?",
        "¿Cuál es el plan de cada bando aquí, y qué debería hacer ahora?",
    ),
    (
        "assistant.prompt_blunder",
        "Find the mistakes in this game and the better move at each.",
        "Encuentra los errores de esta partida y la mejor jugada en cada uno.",
    ),
    (
        "assistant.prompt_explain",
        "Explain this position to a beginner.",
        "Explica esta posición a un principiante.",
    ),
    (
        "assistant.prompt_drills",
        "Suggest practice that would help me in this kind of position.",
        "Sugiere ejercicios que me ayuden en este tipo de posición.",
    ),
    ("assistant.pasted_game", "pasted game", "partida pegada"),
    (
        "assistant.from_image",
        "from image ({percent}%)",
        "desde imagen ({percent}%)",
    ),
    (
        "assistant.context_summary",
        "{sha} · {tokens} tokens · {sections} sections",
        "{sha} · {tokens} tokens · {sections} secciones",
    ),
    (
        "assistant.context_sent",
        "ctx {sha} · {tokens} tokens",
        "ctx {sha} · {tokens} tokens",
    ),
    (
        "assistant.section_chars",
        "{chars} chars",
        "{chars} caracteres",
    ),
    (
        "assistant.section_truncated",
        "{chars} chars · truncated",
        "{chars} caracteres · recortado",
    ),
    ("assistant.section_required", "required", "obligatoria"),
    (
        "assistant.tool_called",
        "tool: {tool}",
        "herramienta: {tool}",
    ),
    (
        "assistant.tokens_in_out",
        "{in} in · {out} out",
        "{in} entrada · {out} salida",
    ),
    ("settings.providers", "Providers", "Proveedores"),
    (
        "settings.providers_hint",
        "Where models come from. The key field is the name of an environment variable or a keyring entry, never the secret itself.",
        "De dónde vienen los modelos. El campo de clave es el nombre de una variable de entorno o entrada del llavero, nunca el secreto.",
    ),
    ("settings.provider_label", "Name", "Nombre"),
    (
        "settings.add_knightlm",
        "Add KnightLM server",
        "Añadir servidor KnightLM",
    ),
    (
        "settings.knightlm_hint",
        "A KnightLM checkpoint served locally is just another OpenAI-compatible provider; no KnightLM code runs in this app.",
        "Un punto de control KnightLM servido localmente es otro proveedor compatible con OpenAI; esta app no ejecuta código de KnightLM.",
    ),
    (
        "settings.key_ref",
        "KEY_REF (env var or keyring:svc/acct)",
        "KEY_REF (variable de entorno o keyring:svc/acct)",
    ),
    ("settings.add_provider", "Add provider", "Añadir proveedor"),
    (
        "settings.scan_local",
        "Scan this machine",
        "Escanear este equipo",
    ),
    ("settings.test", "Test", "Probar"),
    ("settings.fetch_models", "Fetch models", "Obtener modelos"),
    ("settings.no_key", "no key", "sin clave"),
    ("settings.multipv", "Lines to analyse", "Líneas a analizar"),
    (
        "settings.puzzle_rating",
        "Puzzle rating {rating}",
        "Puntuación de problemas {rating}",
    ),
    ("settings.scanning", "Scanning…", "Escaneando…"),
    (
        "settings.endpoints_answered_one",
        "{n} local endpoint answered",
        "{n} servicio local respondió",
    ),
    (
        "settings.endpoints_answered_many",
        "{n} local endpoints answered",
        "{n} servicios locales respondieron",
    ),
    ("settings.engine_named", "Engine: {name}", "Motor: {name}"),
    ("settings.skill_level", "Skill level", "Nivel de juego"),
    ("settings.syzygy_path", "Syzygy path", "Ruta de Syzygy"),
    (
        "settings.engine_failed",
        "Could not start the engine: {error}",
        "No se pudo iniciar el motor: {error}",
    ),
    (
        "settings.uci_options_one",
        "{n} UCI option",
        "{n} opción UCI",
    ),
    (
        "settings.uci_options_many",
        "{n} UCI options",
        "{n} opciones UCI",
    ),
    ("settings.installed", "installed", "instalado"),
    ("settings.not_installed", "not installed", "no instalado"),
    ("settings.custom", "Custom", "Personalizado"),
    ("settings.sound_futuristic", "Futuristic", "Futurista"),
    (
        "settings.piece_set_name",
        "set name (a-z, 0-9, -)",
        "nombre del juego (a-z, 0-9, -)",
    ),
    (
        "settings.key_ok",
        "key ok ({source})",
        "clave correcta ({source})",
    ),
    (
        "settings.key_unresolved",
        "key not found",
        "clave no encontrada",
    ),
    (
        "settings.key_unusable",
        "key reference not usable",
        "referencia de clave no utilizable",
    ),
    ("settings.key_ok_plain", "key ok", "clave correcta"),
    ("settings.key_from_env", "environment", "entorno"),
    ("settings.key_from_keyring", "keyring", "llavero"),
    ("settings.uploading", "uploading…", "subiendo…"),
    ("settings.models_one", "{n} model", "{n} modelo"),
    ("settings.models_many", "{n} models", "{n} modelos"),
    (
        "settings.provider_ok",
        "ok: {models} model(s) in {ms} ms",
        "ok: {models} modelo(s) en {ms} ms",
    ),
    (
        "settings.provider_failed",
        "failed ({code}): {message}",
        "falló ({code}): {message}",
    ),
    ("settings.edit_provider", "Edit", "Editar"),
    ("settings.base_url", "Base URL", "URL base"),
    ("settings.clear_key", "Clear key", "Quitar clave"),
    ("settings.mcp", "MCP (agents)", "MCP (agentes)"),
    (
        "settings.mcp_hint",
        "An agent such as Claude Desktop or opencode connects here and works on the same boards. Writes wait for your approval unless you allow them below.",
        "Un agente como Claude Desktop u opencode se conecta aquí y trabaja en los mismos tableros. Sus cambios esperan tu aprobación salvo que los permitas abajo.",
    ),
    ("settings.mcp_http", "HTTP address", "Dirección HTTP"),
    ("settings.mcp_stdio", "stdio command", "Orden stdio"),
    (
        "settings.mcp_desktop",
        "The desktop app offers MCP over HTTP only; stdio needs the web-server build (rusty-brick-chess mcp). The port changes at each launch unless RBC_PORT pins it.",
        "La app de escritorio ofrece MCP solo por HTTP; stdio necesita la versión servidor web (rusty-brick-chess mcp). El puerto cambia en cada inicio salvo que RBC_PORT lo fije.",
    ),
    ("settings.mcp_token", "Token", "Token"),
    ("settings.mcp_show", "Show", "Mostrar"),
    ("settings.mcp_hide", "Hide", "Ocultar"),
    ("settings.mcp_rotate", "Rotate", "Renovar"),
    (
        "settings.mcp_rotated",
        "New token issued; the old one no longer works. Reconnect your agents.",
        "Nuevo token emitido; el anterior ya no funciona. Vuelve a conectar tus agentes.",
    ),
    (
        "settings.mcp_scopes",
        "Allow without asking",
        "Permitir sin preguntar",
    ),
    (
        "settings.mcp_scope_board",
        "Board changes (moves, arrows, notes)",
        "Cambios en tableros (jugadas, flechas, notas)",
    ),
    (
        "settings.mcp_scope_study",
        "Study content (chapters, text, publishing)",
        "Contenido de estudios (capítulos, texto, publicación)",
    ),
    (
        "settings.mcp_scope_destructive",
        "Deletions and other changes that cannot be undone",
        "Borrados y otros cambios que no se pueden deshacer",
    ),
    ("settings.mcp_saved", "Saved.", "Guardado."),
    ("assistant.composer", "Message", "Mensaje"),
    ("assistant.provider", "Provider", "Proveedor"),
    (
        "assistant.target",
        "Works on: {title}",
        "Trabaja en: {title}",
    ),
    (
        "assistant.tokens_used",
        "Tokens used: {used}",
        "Tokens usados: {used}",
    ),
    (
        "assistant.tokens_of",
        "Tokens used: {used} of {ceiling}",
        "Tokens usados: {used} de {ceiling}",
    ),
    ("assistant.ceiling", "Token ceiling", "Límite de tokens"),
    ("assistant.ceiling_set", "Set ceiling", "Fijar límite"),
    ("assistant.ceiling_clear", "No ceiling", "Sin límite"),
    (
        "assistant.ceiling_invalid",
        "A ceiling is a whole number of tokens above zero.",
        "El límite es un número entero de tokens mayor que cero.",
    ),
    (
        "assistant.ceiling_reached",
        "This conversation has used {used} of its {ceiling}-token ceiling. Raise or clear the ceiling to send more.",
        "Esta conversación ha usado {used} de su límite de {ceiling} tokens. Sube o quita el límite para seguir.",
    ),
    (
        "assistant.no_target",
        "Showing the Analysis position. Use “Set as AI target” on a board to let the assistant work on it.",
        "Muestra la posición de Análisis. Usa «Fijar como objetivo de la IA» en un tablero para que el asistente trabaje en él.",
    ),
    (
        "assistant.provider_default",
        "Model URL (Settings)",
        "URL del modelo (Ajustes)",
    ),
    (
        "playai.bot_note",
        "Always available, nothing to install. It plays random legal moves and answers with a canned message. It is not the AI model.",
        "Siempre disponible, sin instalar nada. Juega jugadas legales al azar y responde con un mensaje fijo. No es el modelo de IA.",
    ),
    (
        "playai.get_size",
        "The model is not on this computer yet. Getting it downloads about 1.4 GB once (about 2.4 GB on disk afterwards): Python (about 70 MB, skipped if you already have Python 3.10 to 3.13), the Python packages (about 240 MB) and the model (about 1.1 GB). Every piece is checked against a fixed checksum. You do not need to install anything yourself.",
        "El modelo aún no está en este equipo. Obtenerlo descarga unos 1,4 GB una sola vez (unos 2,4 GB en disco después): Python (unos 70 MB, se omite si ya tienes Python 3.10 a 3.13), los paquetes de Python (unos 240 MB) y el modelo (unos 1,1 GB). Cada parte se comprueba con una suma de verificación fija. No necesitas instalar nada.",
    ),
    ("playai.get_model", "Get the model", "Obtener el modelo"),
    (
        "playai.no_python",
        "Python 3.10 to 3.13 was not found and this computer has no built-in download of it. Install it from python.org first, or play the test bot.",
        "No se encontró Python 3.10 a 3.13 y este equipo no tiene una descarga integrada. Instálalo desde python.org, o juega con el bot de prueba.",
    ),
    (
        "playai.downloading",
        "Downloading: {done} of {total} MB",
        "Descargando: {done} de {total} MB",
    ),
    (
        "playai.verifying",
        "Checking the download...",
        "Comprobando la descarga...",
    ),
    (
        "playai.setting_up",
        "Setting up Python and the packages the model needs (one time, a few minutes)...",
        "Preparando Python y los paquetes que necesita el modelo (una vez, unos minutos)...",
    ),
    (
        "playai.ready",
        "The model is ready.",
        "El modelo está listo.",
    ),
    (
        "playai.starting",
        "Starting the model...",
        "Iniciando el modelo...",
    ),
    (
        "playai.running",
        "The model is running.",
        "El modelo está en marcha.",
    ),
    (
        "playai.checking",
        "Checking the model...",
        "Comprobando el modelo...",
    ),
    (
        "playai.fake_note",
        "Test mode: a stand-in server is used instead of the real model.",
        "Modo de prueba: se usa un servidor de sustitución en lugar del modelo real.",
    ),
    (
        "playai.use_bot",
        "Play the test bot instead",
        "Jugar con el bot de prueba",
    ),
    (
        "playai.not_registered",
        "KnightLM started, but it is not registered as a model provider. Please try again.",
        "KnightLM se inició, pero no está registrado como proveedor de modelos. Inténtalo de nuevo.",
    ),
    ("playai.stop", "Stop the model", "Detener el modelo"),
    (
        "playai.stop_hint",
        "Frees the memory it uses. The next game starts it again.",
        "Libera la memoria que usa. La próxima partida lo vuelve a iniciar.",
    ),
];

/// Like [`t`], but substitutes `{name}` placeholders. Used for messages that
/// carry counts or names so the sentence can be translated as a whole.
/// Values go in verbatim in one pass: a player or file name that contains
/// `{error}` is not itself substituted. A placeholder with no value is kept.
pub fn tf(lang: &str, key: &str, args: &[(&str, String)]) -> String {
    let mut rest = t(lang, key);
    let mut out = String::with_capacity(rest.len());
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after.find('}').and_then(|close| {
            let name = &after[..close];
            args.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, value)| (close, value))
        });
        match value {
            Some((close, value)) => {
                out.push_str(value);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Like [`tf`] with `{n}` set to `n`, from the `one` row when `n` is 1 and the
/// `many` row otherwise. Callers name both keys, so the key test sees them.
pub fn tn<N: PartialEq + From<u8> + ToString>(
    lang: &str,
    n: N,
    one: &str,
    many: &str,
    args: &[(&str, String)],
) -> String {
    let key = if n == N::from(1) { one } else { many };
    let mut all = vec![("n", n.to_string())];
    all.extend_from_slice(args);
    tf(lang, key, &all)
}

/// "White" or "Black".
pub fn side(lang: &str, white: bool) -> &'static str {
    t(
        lang,
        if white {
            "common.white"
        } else {
            "common.black"
        },
    )
}

pub fn t(lang: &str, key: &str) -> &'static str {
    let row = STRINGS.iter().find(|(k, _, _)| *k == key);
    match row {
        Some((_, en, _)) if lang != "es" => en,
        Some((_, _, es)) => es,
        None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The .rs files under src/ other than this one, as (path, text).
    fn sources() -> Vec<(String, String)> {
        let root = crate::source_rules::root();
        let mut files = Vec::new();
        crate::source_rules::rust_sources(&root.join("src"), &mut files);
        files
            .into_iter()
            .filter(|path| !path.ends_with("i18n.rs"))
            .map(|path| {
                let text = std::fs::read_to_string(&path).expect("read source");
                let file = path.strip_prefix(&root).unwrap_or(&path).display();
                (file.to_string(), text)
            })
            .collect()
    }

    /// Every string literal in `source` made only of the characters a key
    /// uses. Anchored on each quote, so a `'"'` char literal or an escaped
    /// quote cannot put the scan out of step for the rest of a file.
    fn key_shaped(source: &str) -> impl Iterator<Item = &str> {
        source.match_indices('"').filter_map(|(open, _)| {
            let body = &source[open + 1..];
            let len = body
                .bytes()
                .take_while(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'.' || *b == b'_'
                })
                .count();
            (body.as_bytes().get(len) == Some(&b'"')).then(|| &body[..len])
        })
    }

    /// Every key the sources name must exist in the table.
    ///
    /// `t` returns "" for a key it does not know, so a missing key renders as
    /// a blank label rather than a crash, and nobody notices. Any literal
    /// shaped like a known key family (`"review.x"`, `"common.x"`, ...) must
    /// be a key, wherever it sits: helpers, tables and matches pass keys
    /// around as data. Any literal handed to `i18n::t`, `tf` or `i18n::tn`
    /// must be a key, whatever its family.
    #[test]
    fn every_key_the_sources_name_exists() {
        let families: std::collections::BTreeSet<&str> = STRINGS
            .iter()
            .filter_map(|(key, _, _)| key.split_once('.').map(|(family, _)| family))
            .collect();
        let known = |key: &str| STRINGS.iter().any(|(k, _, _)| *k == key);
        let mut missing: Vec<String> = Vec::new();
        for (file, source) in sources() {
            for piece in key_shaped(&source) {
                if let Some((family, rest)) = piece.split_once('.')
                    && families.contains(family)
                    && !rest.is_empty()
                    && !known(piece)
                {
                    missing.push(format!("{piece} in {file}"));
                }
            }
            for piece in literals_in(&source) {
                if !known(&piece) {
                    missing.push(format!("{piece} in {file}"));
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "keys with no string: {missing:#?}");
    }

    /// A row no source names is never shown, yet still asks to be translated
    /// and kept in step. Keys are only ever written out as literals, so a
    /// row whose key appears in no source is dead.
    #[test]
    fn every_row_is_named_by_a_source() {
        let sources = sources();
        let named: std::collections::BTreeSet<&str> = sources
            .iter()
            .flat_map(|(_, source)| key_shaped(source))
            .collect();
        let unused: Vec<&str> = STRINGS
            .iter()
            .map(|(key, _, _)| *key)
            .filter(|key| !named.contains(key))
            .collect();
        assert!(unused.is_empty(), "rows no source names: {unused:?}");
    }

    /// `t` finds the first row of a key, so a second row is never shown.
    #[test]
    fn no_key_is_defined_twice() {
        let mut seen = std::collections::BTreeSet::new();
        let twice: Vec<&str> = STRINGS
            .iter()
            .map(|(key, _, _)| *key)
            .filter(|key| !seen.insert(*key))
            .collect();
        assert!(twice.is_empty(), "keys defined twice: {twice:?}");
    }

    #[test]
    fn a_key_nobody_knows_returns_empty_rather_than_panicking() {
        assert_eq!(t("en", "no.such.key"), "");
    }

    #[test]
    fn side_names_the_colour() {
        assert_eq!(side("en", false), "Black");
        assert_eq!(side("es", true), "Blancas");
    }

    /// Names come from PGN headers and file names, so a value may look like a
    /// placeholder; it must reach the screen as written.
    #[test]
    fn tf_never_substitutes_inside_a_value() {
        let names =
            |white: &str, black: &str| [("white", white.to_string()), ("black", black.to_string())];
        assert_eq!(tf("en", "db.vs", &names("{black}", "B")), "{black} vs B");
        assert_eq!(
            tf(
                "en",
                "status.d08",
                &[("name", "{error}.pgn".into()), ("error", "boom".into())]
            ),
            "{error}.pgn: boom"
        );
        assert_eq!(tf("es", "db.vs", &names("Ann", "Bob")), "Ann contra Bob");
        assert_eq!(
            tf("en", "db.vs", &[("white", "Ann".into())]),
            "Ann vs {black}"
        );
    }

    #[test]
    fn tn_picks_the_singular_row_only_for_one() {
        let games = |lang, n: i64| tn(lang, n, "db.count_1", "db.count", &[]);
        assert_eq!(games("en", 1), "1 game");
        assert_eq!(games("en", 2), "2 games");
        assert_eq!(games("en", 0), "0 games");
        assert_eq!(games("es", 1), "1 partida");
        assert_eq!(games("es", 3), "3 partidas");
        let why = [("why", "Checkmate".to_string())];
        assert_eq!(
            tn("en", 1usize, "play.result_line_1", "play.result_line", &why),
            "Checkmate, after 1 move."
        );
        assert_eq!(
            tn("en", 4usize, "play.result_line_1", "play.result_line", &why),
            "Checkmate, after 4 moves."
        );
    }

    /// Both languages are present for every key: a half-filled row shows English
    /// to a Spanish reader, which is the quiet kind of untranslated.
    #[test]
    fn no_row_has_an_empty_translation() {
        let empty: Vec<&str> = STRINGS
            .iter()
            .filter(|(_, en, es)| en.trim().is_empty() || es.trim().is_empty())
            .map(|(key, _, _)| *key)
            .collect();
        assert!(empty.is_empty(), "rows missing a language: {empty:?}");
    }

    /// The key literals of `i18n::t(&lang, "…")` and `tf(…, "…", …)` calls,
    /// and both of `i18n::tn(&lang, n, "…", "…", …)`.
    fn literals_in(source: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (needle, keys) in [("i18n::t(", 1), ("tf(", 1), ("i18n::tn(", 2)] {
            for (at, _) in source.match_indices(needle) {
                let args = &source[at + needle.len()..];
                for candidate in args.split('"').skip(1).step_by(2).take(keys) {
                    // Keys are dotted identifiers; this skips the prose a `tf`
                    // template or an unrelated call may pass in the same shape.
                    if candidate.contains('.')
                        && candidate.chars().all(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || "._".contains(c)
                        })
                    {
                        found.push(candidate.to_string());
                    }
                }
            }
        }
        found
    }

    #[test]
    fn literals_in_reads_both_keys_of_tn() {
        let call = r#"i18n::tn(&lang, n, "db.count_1", "db.count", &[])"#;
        assert_eq!(literals_in(call), ["db.count_1", "db.count"]);
    }
}
