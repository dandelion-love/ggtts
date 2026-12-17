Feature: Review Cantonese speech at a convenient time
  As a listener reviewing a passage
  I want to choose when audio starts and revisit a difficult phrase

  Background:
    Given a ready voice and readable text

  Rule: The listener controls when sound begins
    Scenario: Listen to a new passage immediately
      Given no saved read matches the passage
      When I choose Speak
      Then playback starts as speech is generated

    Scenario: Prepare quietly even with a saved match
      Given an exact saved read exists
      When I choose Render
      Then a fresh recording is generated without live playback
      And the finished recording waits for Play

    Scenario: Cancel an unfinished recording
      When I stop Render before completion
      Then the unfinished recording is unavailable for playback or saving

    Scenario: Recover from a failed generation
      When generation fails before completion
      Then no partial file is offered as the completed read
      And I can start another read

  Rule: Playback uses the completed file
    Scenario Outline: Review a phrase after either mode
      Given a read completed via <mode>
      When I press Play and pause
      And I seek to halfway and resume
      Then the recording continues from halfway without another generation
      When I restart playback
      Then the playhead returns to the beginning

      Examples:
        | mode   |
        | Speak  |
        | Render |

    Scenario: Change the interface language while paused
      Given playback is paused in the English interface
      When I switch to Traditional Chinese for Hong Kong
      Then the controls use the selected language
      And the recording, text, voice and paused position are unchanged
