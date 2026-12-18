Feature: Export an audiobook

  @choose
  Scenario: Choose the book and destination
    Given I have an EPUB and compatible voice on Windows
    When I open the book and choose Export audiobook
    Then I can select an output file for offline rendering

  @publish
  Scenario: Publish FLAC or chaptered M4B
    Given the export has completed all chapters
    When the app publishes the result
    Then the output file contains the rendered audiobook

  @stop
  Scenario: Stop and resume
    Given export has saved at least one chunk
    When I stop, then export again with the same inputs and destination
    Then the stopped export publishes no final file and the retry produces audio

  @changed
  Scenario: Reject incompatible resume data
    Given the work directory contains earlier results
    When I export after changing the model file
    Then the old chunks are not reused with the new model

  @protected
  Scenario: Protect the destination
    Given the destination already contains a file
    When I attempt to export to that path
    Then export fails and the existing bytes are preserved
