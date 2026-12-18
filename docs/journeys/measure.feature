Feature: Measure an existing recording

  @audio
  Scenario: Start with existing audio
    Given I have an existing FLAC
    When I run ggtts-measure with that file
    Then measurement needs no model files or synthesis

  @instrument
  Scenario: Select an instrument
    Given I have selected an audio instrument and know the file is raw
    When I set --audio-state raw
    Then the envelope and merged report record raw audio provenance

  @report
  Scenario: Read the report
    Given the same instrument receives the same FLAC and audio state
    When I compare the render-time and standalone envelopes
    Then their checked fields and input hashes agree

  @failed
  Scenario: Inspect an incomplete result
    Given a selected instrument is required
    When the instrument fails
    Then the command exits with status 3 and marks the measurement incomplete

  @preserve
  Scenario: Keep the source for retry
    Given a fixture instrument writes to its supplied audio path
    When the measurement runs
    Then the instrument is marked failed and the source remains byte-identical

  @export
  Scenario: Export a shareable copy
    Given I have a merged report
    When I export to a new JSON path
    Then the exporter writes the separate copy and preserves the original
