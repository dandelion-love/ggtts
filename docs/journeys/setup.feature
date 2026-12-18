Feature: Install and prepare a voice

  @catalog
  Scenario: Choose a published model
    Given the reader needs a voice
    When I select a compatible release in Settings and save
    Then Reader uses the saved release selection

  @download
  Scenario: Grant a folder and download
    Given Android has no installed model
    When I choose Download model and grant a folder
    Then the app can install and prepare the selected release

  @verify
  Scenario: Verify published files
    Given a published file is being transferred
    When the provider stores the expected bytes
    Then the verified document is published

  @manual
  Scenario: Supply matching local files
    Given I have manual files
    When I save a compatible selection
    Then the app retains the chosen files for preparation

  @voice
  Scenario: Supply a prepared Kitten voice
    Given the selected release is Kitten
    When I select a compatible prepared voice JSON
    Then Settings retains the prepared voice with the release

  @cache
  Scenario: Reuse verified files
    Given verified files are already present
    When I prepare the same release again
    Then the resolver can reuse the verified assets

  @ready
  Scenario: Prepare the selected release
    Given the compatible files are accessible locally
    When I prepare the voice and read offline
    Then Reader can use the local assets for speech

  @recover
  Scenario: Recover the previous selection
    Given the Android model folder is unavailable
    When I try another folder without a usable installation
    Then the previous settings and inventory survive

  @retry
  Scenario: Explicitly redownload
    Given the selected installation remains unavailable
    When I choose the explicit redownload action
    Then only the unavailable installation is forgotten
