Feature: Review Cantonese speech at a convenient time
  As a listener reviewing a passage
  I want to choose when audio starts and revisit a difficult phrase

  Background:
    Given a ready voice and readable text

  Rule: The listener controls when sound begins
    @choose
    Scenario: Choose how to hear a passage
      When I enter readable text
      Then Speak and Render are available

    @live
    Scenario: Listen to a new passage immediately
      Given no eligible saved or pending read matches the passage
      When I choose Speak
      Then playback starts as speech is generated

    @reuse
    Scenario: Speak again after saving
      Given I saved the only matching recording
      When I choose Speak with the same text, model, voice and render settings
      Then the saved audio plays without another generation
      And the reader offers no Save or Discard action for that copy

    @silent
    Scenario: Prepare quietly even with a pending match
      Given an exact completed unsaved read exists
      When I choose Render
      Then a fresh recording is generated without live playback
      And the finished recording waits for Play

    @cancel
    Scenario: Cancel an unfinished recording
      When I stop Render before completion
      Then the unfinished recording is unavailable for playback or saving

    @failure
    Scenario: Recover from a failed generation
      When generation fails before completion
      Then no partial file is offered as the completed read
      And I can start another read

    @away
    Scenario: Listen with another app open
      Given a read is playing in the Android reader
      When I open another app or turn the screen off
      Then the read goes on to its end
      And a notification lets me pause, resume or stop it

  Rule: Playback uses the completed file
    @review
    Scenario Outline: Review a phrase after <mode>
      Given a read completed via <mode>
      When I press Play and pause
      And I seek to halfway and resume
      Then the recording continues from halfway without another generation
      When I drag the position back to 0:00
      Then the playhead returns to the beginning

      Examples:
        | mode   |
        | Speak  |
        | Render |

    @transport
    Scenario: Return to the start of a paused recording
      Given a completed recording is playing
      When I pause, seek and drag the position back to 0:00
      Then the playhead returns to the beginning without generating speech

    @retry
    Scenario: Retry playback when the file fails to open
      Given a completed recording
      When the player fails to open the recording
      Then the player shows an error
      And another Play attempt can start the recording

    @language
    Scenario: Change the interface language while paused
      Given playback is paused in the English interface
      When I switch to Traditional Chinese for Hong Kong
      Then the controls use the selected language
      And the recording, text, voice and paused position are unchanged

  Rule: The listener chooses which language to read in
    @readin
    Scenario: Read in another language the model has
      Given the model file lists more than one language
      When I pick another reading language beside the voice
      And I choose Speak or Render
      Then the passage is read in that language
      And the choice is still there after a restart

    @lacks
    Scenario: The model cannot read the chosen language
      Given I chose a language that the loaded model does not have
      When I choose Speak or Render
      Then the reader says which language the model cannot read
      And no audio is generated in another language
      And the reading language can be changed there

    @anyway
    Scenario: The model cannot be told a language
      Given I chose a language and loaded a model that takes none
      When I choose Speak or Render
      Then the reader asks before it reads
      When I choose Read anyway
      Then reads go on without asking until the model or the language changes
