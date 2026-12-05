# Start Cattery on the session used last

Status: Accepted

## Context

Cattery's sessions outlive its windows and Cattery itself: quitting leaves
them running in Cattery's daemon. Starting Cattery opened a new session all
the same, so getting back to the work left running took the session palette
every time, and the new session was left behind unused.

## Decision

Cattery starts on the session used last, where one runs, and a setting in
Cattery's own file starts it on a new session instead. A folder Cattery is
started to open still gets a new session.

## Alternatives considered

- Keep starting on a new session, with reopening the last as the setting.
  The daemon keeps sessions so that they can be returned to; a start that
  leaves them out of sight works against that.
- Reopen every session that was shown when Cattery quit. The daemon does not
  know which sessions had windows, so Cattery would have to keep a record of
  its own across runs and mend it whenever a session ended without it.

## Consequences

- A plain start no longer creates a session while one is running; New
  Window does.
- The session shown at start may be one whose program is busy or whose
  directory is not where Cattery was started from.
