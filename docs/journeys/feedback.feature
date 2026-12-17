Feature: Offline desktop feedback

  @render
  Scenario: Render FLAC, HTML and provenance
    Given the CLI has a text and an engine
    When I render FLAC with the feedback-page option
    Then the embedded page clips match the corresponding spans of the written FLAC

  @play
  Scenario: Play the verified page offline
    Given the verified page is open in a FLAC-capable browser
    When I play an embedded clip offline
    Then playback reaches the end

  @mark
  Scenario: Mark characters, rate and recover a draft
    Given I have marked a character and entered a rating and notes
    When I reload with the same input and browser profile
    Then the same-input draft restores when browser storage is available

  @export
  Scenario: Validate and save the result sidecar
    Given the browser exported feedback for the verified page
    When I save it with the matching FLAC and companion
    Then a validated sidecar is written beside the audio

  @wrong
  Scenario: Reject the wrong audio identity
    Given the selected FLAC or provenance differs from the original
    When the desktop helper verifies the page artifacts
    Then validation refuses the mismatched set before publication
