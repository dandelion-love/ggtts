Feature: Install and prepare a voice

  @catalog
  Scenario: Choose a published model
    Given the reader needs a voice
    When I select a compatible release in Settings and choose Apply and reload
    Then Reader uses the saved release selection
    And it asks before it downloads files that are missing

  @versions
  Scenario: Choose another version or size
    Given the selected model has several versions or sizes
    When I open Version and size on its card
    Then I can choose an older version or the 8-bit file
    And the card gives the latest version in 4-bit until I do

  @ask
  Scenario: Be asked before a download
    Given the files of the model I chose are not on my device
    When I choose Apply and reload
    Then the reader says how large the download is and asks before it starts
    And Not now keeps the model that I was using

  @offer
  Scenario: See that a newer version is available
    Given my model has a newer version and I have the files of the older one
    When I open Settings after an update of the app
    Then one line names the new version, what it adds and how much it downloads
    And the reader keeps the model I have and downloads nothing

  @update
  Scenario: Update the model
    Given Settings offers a newer version of my model
    When I press Update
    Then only the files that changed are downloaded and the reader uses the newer version
    And the older version stays under Version and size and in my folder

  @keep
  Scenario: Go on after an update that did not finish
    Given I pressed Update
    When the download is stopped or fails
    Then the reader uses the model I had, also after a restart

  @download
  Scenario: Grant a folder and download
    Given Android has no installed model
    When I choose Download model and grant a folder
    Then the app says why it needs the folder and shows one progress bar for all the files
    And it can install and prepare the selected release

  @verify
  Scenario: Verify published files
    Given a published file is being transferred
    When the provider stores the expected bytes
    Then the verified document is published

  @manual
  Scenario: Supply matching local files
    Given I have manual files
    When I choose a compatible selection and Apply and reload
    Then the app retains the chosen files for preparation

  @voice
  Scenario: Supply a prepared Kitten voice
    Given the selected release is Kitten
    When I select a compatible prepared voice JSON
    Then Settings retains the prepared voice with the release

  @cache
  Scenario: Reuse verified files
    Given Android has lost its inventory but the published files remain
    When I choose Use existing folder and select their folder
    Then matching files are verified and reused offline
    And I can choose to download only missing files if the set is incomplete

  @ready
  Scenario: Prepare the selected release
    Given the compatible files are accessible locally
    When I prepare the voice and read offline
    Then Reader can use the local assets for speech

  @allow
  Scenario: Allow the model folder again
    Given I reinstalled the app and Android restored its settings
    When I choose Allow folder access and pick the same folder
    Then the model loads without a download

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
