Feature: Terminal rendering

  @catalog
  Scenario: List published models
    Given I have the release CLI
    When I run ggtts-render --models
    Then I see the model names, size, licence, cache state and default

  @select
  Scenario: Choose model files
    Given I have a catalog name or local GGUF files
    When I pass a name or a filesystem path as --model
    Then the CLI resolves the release or opens the explicit path

  @offline
  Scenario: Recover from missing model files
    Given the selected release is absent from the cache
    When I render offline in a build with engine support
    Then the command fails and identifies the missing files and URLs
    And the existing destination FLAC is unchanged

  @flac
  Scenario: Save a FLAC
    Given model files are available
    When I render text or a story to --out
    Then I get a FLAC and an instrument report can identify its audio state

  @stream
  Scenario: Stream audio as it renders
    Given I have a renderable story
    When I request stdout streaming and a separate FLAC
    Then stdout carries WAV data while the FLAC goes to its own path

  @flags
  Scenario: Correct conflicting stream options
    Given a story input and an existing stream file
    When I request raw mode and a level-setting window together
    Then the command fails and leaves that stream file intact

  @input
  Scenario: Correct empty or punctuation-only input
    Given the destination already contains a sentinel
    When I submit empty or punctuation-only input
    Then validation rejects it and preserves the destination bytes

  @provenance
  Scenario: Record the model files
    Given a render has explicit model files
    When I ask for a timing report
    Then the report records the model files in the documented schema

  @judge
  Scenario: Check and redraw story chunks
    Given a story render has redraws and a judge enabled
    When a chunk loses text
    Then the chunk is redrawn and the judge decision is recorded in the trace
