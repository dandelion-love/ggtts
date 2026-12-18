Feature: Prepare a local voice

  @picker
  Scenario: Open the Voice menu
    Given the reader shows the model default
    When I choose Add or manage voices
    Then the library opens without changing my voice

  @library
  Scenario: Choose a recording method
    Given the library is empty
    When I open voice setup
    Then I can record or import a clip

  @guided
  Scenario: Read a guided prompt
    Given I choose Record a voice
    When I start and stop recording
    Then I can continue with the displayed words

  @importClip
  Scenario: Pair audio with text
    Given I choose Import a recording
    When I select a clip without a transcript
    Then I must enter the spoken words to continue

  @denied
  Scenario: Recover from denied access
    Given microphone access is denied
    When I try to record
    Then I can return to import instead

  @review
  Scenario: Review the words and consent
    Given I have audio and a transcript
    When I edit the words after confirmation
    Then I must confirm again before saving

  @saved
  Scenario: Select a saved reference
    Given a reference is saved
    When I choose Use
    Then the reader selects the prepared voice
    And the next read uses that voice with the model files still open

  @missing
  Scenario: Keep a reference after failure
    Given the encoder is missing
    When I choose Use
    Then the reference stays saved and the reader selection stays unchanged

  @reset
  Scenario: Return to a model voice
    Given a reference is selected
    When I choose Model default
    Then the saved reference remains available
