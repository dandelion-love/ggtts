Feature: Native Android demo

  @import
  Scenario: Import model files
    Given I have the files required for a voice
    When I import its valid model files
    Then the app can list the imported files

  @receive
  Scenario: Receive text into the card
    Given I share plain text to the demo
    When the demo receives the handoff
    Then the text fills the card for review before I start speech

  @invalid
  Scenario: Refuse unusable input
    Given a handoff contains unsupported input or no text
    When the demo receives it
    Then the handoff is refused and does not start speech

  @read
  Scenario: Press Read aloud
    Given the text and voice are ready
    When I press Read aloud
    Then playback receives the first chunk before the full read finishes rendering

  @missing
  Scenario: Restore missing model access
    Given a saved model cannot be loaded
    When I press Read aloud
    Then the app reports the load problem without starting speech and remains usable

  @background
  Scenario: Use background media controls
    Given a read is active in the app service
    When I use Pause and then Play
    Then the read pauses and resumes

  @stop
  Scenario: Stop the active read
    Given the app is reading
    When I press Stop
    Then playback stops and the renderer exits at the next chunk
