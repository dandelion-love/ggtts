Feature: Export an audiobook

  @choose
  Scenario: Choose the book and destination
    Given I have a compatible voice on Windows or Android
    When I choose Export audiobook
    Then the open book is exported, or I select an EPUB if no book is open
    And I can choose where to save the audiobook
    And the audiobook is read in the reading language

  @android
  Scenario: Choose a format and folder on Android
    Given I chose Export audiobook for a book on Android
    When I read what each format is for, choose M4B or FLAC and grant access to a folder
    Then I can follow progress while the reader is in the background

  @continue
  Scenario: Continue an interrupted Android export
    Given Android stopped an export before the audiobook reached my folder
    When I choose Continue export with matching settings
    Then the reader reuses finished chapters and publishes the completed file
    And the book goes on in the language it was started in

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

  @updatedModel
  Scenario: Continue after an update of the model
    Given I stopped an export and then updated the model to a newer version
    When I continue the export
    Then the book goes on with the version it was started with
    And the reader keeps the newer version

  @typedCodec
  Scenario: Continue after typing a codec path on Android
    Given I started a book with a codec path I typed in Settings
    And I updated the reader model from v0.0.5 to v0.0.6
    When I choose Continue export
    Then the book uses v0.0.5 if installed and v0.0.6 if the original is gone
    And the reader keeps v0.0.6 and my codec path

  @resumeLanguage
  Scenario: Continue a book after both the model and saved language change
    Given I stopped an Android export that used my saved language of English
    And I updated the model and changed my saved language to Cantonese
    When I choose Continue export with the original model still installed
    Then the book continues in English with its original model
    And the reader keeps the newer model

  @changedLanguage
  Scenario: Export again in another language
    Given I stopped an export and then chose another reading language
    When I export the same book to the same destination
    Then every chapter is rendered again in the language chosen now

  @lacksLanguage
  Scenario: The model cannot continue the audiobook
    Given an unfinished export was started in a language that the loaded model does not have
    When I choose Continue export
    Then the reader names the language and asks for the model it was started with
    And the unfinished export is kept

  @protected
  Scenario: Protect the destination
    Given the destination already contains a file
    When I attempt to export to that path
    Then export fails and the existing bytes are preserved
