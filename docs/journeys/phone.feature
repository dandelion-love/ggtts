Feature: Queue passages and share reads on Android

  @shared
  Scenario: Take text from another app
    Given the reader has text on its page
    When I share text to ggtts from another app
    Then the page keeps its text until I choose Use shared text
    And Discard shared text leaves the page as it was

  @queue
  Scenario: Queue passages to render later
    Given a voice is ready
    When I choose Render later for a passage
    Then the passage waits in the queue with the voice and settings it has now
    And I can remove it from the queue

  @running
  Scenario: Render the queue
    Given passages wait in the queue
    When I press Start
    Then they are rendered one after the other into Saved reads without playing
    And Stop keeps the passage in hand in the queue

  @failed
  Scenario: Try a failed passage again
    Given a passage in the queue could not be rendered
    When I open the queue
    Then the passage says why
    And Start tries it again

  @notice
  Scenario: Follow the queue from its notification
    Given the queue is running
    When I open another app or turn the screen off
    Then the queue goes on
    And its notification shows the progress and has Stop

  @options
  Scenario: Give a saved read away
    Given a read is in Saved reads
    When I open its Read options
    Then I can share its audio or save a copy to Music

  @feedback
  Scenario: Mark what sounds wrong
    Given a read is in Saved reads
    When I choose Give feedback, mark a character and submit
    Then the feedback is saved on the phone beside the recording
    And nothing is sent until I choose Share feedback
