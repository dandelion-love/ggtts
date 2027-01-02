Feature: Set the display language

  @default
  Scenario: Open Settings in English
    Given the system language is Chinese and no app preference is saved
    When I open Settings
    Then the display language is English

  @select
  Scenario: Choose Hong Kong Traditional Chinese
    Given Settings is open
    When I change Display language to Hong Kong Traditional Chinese and reopen the app
    Then the selected display language is restored

  @fallback
  Scenario: Fall back to English
    Given the stored display language tag is unknown
    When the app resolves the saved tag
    Then the display uses English

  @paused
  Scenario: Switch while paused and resume
    Given a completed recording is paused
    When I change the display language and resume
    Then the source text and voice options are preserved and the same recording resumes

  @licences
  Scenario: View the version and licences
    Given the Reader is open
    When I choose About ggtts using the information button or Settings
    Then I see the app version and build number
    And I can read the app licence offline and browse package notices
    And expanding a published model shows the file licences and sources when available

  @unsaved
  Scenario: Leave Settings with a choice that is not saved
    Given I chose another model in Settings
    When I go back without saving
    Then the app asks once whether to load it, with the size of what it may download, or to keep the current model
    And closing the question keeps me in Settings
