Feature: Export an audiobook

  @choose
  Scenario: Choose the book and destination
    Given I have a compatible voice on Windows or Android
    When I choose Export audiobook and select an EPUB
    Then I can choose where to save the audiobook

  @android
  Scenario: Choose a format and folder on Android
    Given I selected an EPUB to export on Android
    When I choose M4B or FLAC and grant access to a folder
    Then I can follow progress while the reader is in the background

  @continue
  Scenario: Continue an interrupted Android export
    Given Android stopped an export before the audiobook reached my folder
    When I choose Continue export with matching settings
    Then the reader reuses finished chapters and publishes the completed file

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
