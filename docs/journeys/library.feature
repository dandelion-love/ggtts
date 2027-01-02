Feature: Keep or replay a recording

  @pending
  Scenario: Finish a recording
    Given a read has started
    When generation completes
    Then the staged file is ready for a decision

  @match
  Scenario: Speak the same text
    Given an eligible matching pending file exists
    When I choose Speak
    Then the player receives that file without another worker

  @render
  Scenario: Render a fresh copy
    Given the pending recording still matches
    When I choose Render
    Then a second worker produces another recording without replay

  @fallback
  Scenario: Recover from player failure
    Given a match exists
    When the player fails to open it
    Then the reader generates again without reporting a successful handoff

  @recover
  Scenario: Reopen pending reads
    Given a completed file remains pending
    When I reopen the library
    Then only finished stages are available for recovery

  @discard
  Scenario: Discard pending audio
    Given I do not need the completed take
    When I discard it
    Then the pending stage is removed

  @save
  Scenario: Save to the library
    Given the current read is pending
    When I recover it
    Then the player follows the published path

  @savedReplay
  Scenario: Speak after saving
    Given the only match was saved
    When I choose Speak
    Then the saved file plays without starting another worker
    And Save and Discard stay hidden

  @savedFinish
  Scenario: Finish a saved replay
    Given the player is replaying a saved take
    When playback finishes
    Then the completed player keeps the saved file selected

  @newest
  Scenario: Compare saved and pending takes
    Given several takes have the same replay key
    When I save an older take and choose Speak
    Then the most recently completed eligible take still wins

  @play
  Scenario: Play from Saved reads
    Given a saved recording exists
    When I choose Play
    Then the player opens its file

  @language
  Scenario: See which language a take was made in
    Given I made a recording in one reading language and chose another
    When I open its player or Saved reads
    Then the language it was made in is named
    And Render again makes a new take in the language chosen now

  @missing
  Scenario: Remove a missing entry
    Given the file is missing
    When I open Saved reads
    Then I can remove the stale entry

  @remove
  Scenario: Delete a saved recording
    Given a recording exists
    When I inspect its actions
    Then Delete is available

  @stopOpening
  Scenario: Stop while opening a saved file
    Given Speak is still opening a saved recording
    When I press Stop
    Then the player closes without waiting for the file to open
    And a late opening error does not start generation

  @empty
  Scenario: Open Saved reads with nothing in them
    Given no read was saved
    When I open Saved reads
    Then the page says how to save one
