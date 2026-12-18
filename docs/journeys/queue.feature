Feature: Saved reads and queue

  @queue
  Scenario: Queue a silent FLAC render
    Given a passage and voice are ready
    When I choose Render for later
    Then the queued worker saves a titled FLAC in the background

  @resume
  Scenario: Resume a cut-off item
    Given an item was rendering when the process was interrupted
    When I reopen the app
    Then the interrupted item returns to the queue without duplicating settled items

  @failed
  Scenario: Continue after an item fails
    Given a queued item cannot render
    When the worker processes the queue
    Then the failed item saves nothing and the next item still completes

  @saved
  Scenario: Play, share or delete saved audio
    Given the demo has saved audio in Music/ggtts
    When I open Saved reads
    Then the list offers Play, Share and Delete

  @private
  Scenario: Open feedback for a verified private read
    Given a private read has verified audio and completed playback evidence
    When I open Feedback and save annotations
    Then the result is bound to the prepared page and read

  @export
  Scenario: Export audio and matching feedback
    Given a verified private read has saved matching feedback
    When I export audio and feedback to a writable folder
    Then the matching pair can be reopened with its identity checked

  @legacy
  Scenario: Keep legacy or mismatched audio feedback-ineligible
    Given a recording is playable but lacks matching saved evidence
    When I check whether feedback can be exported
    Then the app does not offer an export for that recording
