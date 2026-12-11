use super::*;

#[derive(Deserialize)]
pub struct StreamQuery {
    /// The last event id the client saw; 0 or absent replays from the start.
    #[serde(default)]
    pub after: Option<u64>,
}

/// `GET /api/ai/sessions/{id}/stream?after=<event id>`
///
/// Server-sent events carrying the normalized turn stream. The `id:` of each
/// event is its cursor, so a browser `EventSource` reconnects with
/// `Last-Event-ID` and only receives what it missed. Events are read from the
/// stored log rather than pushed from the running turn, which means a client
/// that connects late, or reconnects after a drop, sees exactly the same stream.
/// Where a stream starts: after the later of `?after=` and the browser's
/// `Last-Event-ID`. An `EventSource` reconnects to the URL it was opened with,
/// so `?after=` alone replayed everything since the first connect and the
/// client showed the turn's text twice.
fn resume_cursor(after: Option<u64>, headers: &axum::http::HeaderMap) -> u64 {
    let last_seen = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    after.unwrap_or(0).max(last_seen.unwrap_or(0))
}

pub async fn stream_ai_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<StreamQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Sse<impl tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>>>, ApiError>
{
    if state.db.ai_session(&id)?.is_none() {
        return Err(ApiError::NotFound);
    }
    let db = state.db.clone();
    let (sender, receiver) = tokio::sync::mpsc::channel(64);
    let mut cursor = resume_cursor(query.after, &headers);

    tokio::spawn(async move {
        use rbc_ai::events::{EventLog, StreamKey};
        let stream = StreamKey::session(id);
        // Polling the log keeps this stateless: the turn being streamed is one
        // request on another connection, and a finished turn needs no live
        // channel to exist any more.
        let mut quiet_polls = 0u32;
        loop {
            match EventLog::new(&db).replay(&stream, cursor) {
                Ok(events) if !events.is_empty() => {
                    quiet_polls = 0;
                    for event in events {
                        cursor = event.event_id;
                        let data = match serde_json::to_string(&event) {
                            Ok(data) => data,
                            Err(_) => continue,
                        };
                        let item = Ok(Event::default()
                            .event("ai")
                            .id(cursor.to_string())
                            .data(data));
                        if sender.send(item).await.is_err() {
                            return; // the client went away
                        }
                    }
                    continue; // the log is read in pages; there may be more
                }
                Ok(_) => {
                    quiet_polls += 1;
                    if quiet_polls.is_multiple_of(20) {
                        let keep = Ok(Event::default().comment("keep-alive"));
                        if sender.send(keep).await.is_err() {
                            return;
                        }
                    }
                    // About two minutes of silence closes an abandoned tab.
                    if quiet_polls > 480 {
                        return;
                    }
                }
                Err(_) => return,
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    });

    Ok(
        Sse::new(tokio_stream::wrappers::ReceiverStream::new(receiver))
            .keep_alive(KeepAlive::default()),
    )
}

#[cfg(test)]
mod tests {
    use super::resume_cursor;

    #[test]
    fn a_reconnect_resumes_after_the_last_event_seen() {
        let mut headers = axum::http::HeaderMap::new();
        assert_eq!(resume_cursor(Some(5), &headers), 5);
        headers.insert("last-event-id", "42".parse().unwrap());
        assert_eq!(resume_cursor(Some(5), &headers), 42);
        assert_eq!(resume_cursor(None, &headers), 42);
        headers.insert("last-event-id", "junk".parse().unwrap());
        assert_eq!(resume_cursor(Some(5), &headers), 5);
    }
}
