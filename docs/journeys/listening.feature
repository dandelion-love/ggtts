Feature: Listening assignments

  @signin
  Scenario: Sign in and choose an assignment
    Given someone has invited me and given me an address and account
    When I open Listening tests from the menu, sign in and select an assigned session
    Then I can select a clip from that session

  @play
  Scenario: Play the supplied clip
    Given a selected clip has an expired audio URL
    When I fetch its audio
    Then the app requests a fresh URL and fetches the audio without API credentials

  @prepare
  Scenario: Prepare the bound feedback page
    Given I have selected one assigned clip
    When I prepare its shared feedback page
    Then the page embeds its text and audio with a bound input digest

  @android
  Scenario: Return feedback from Android
    Given a feedback page is ready in the Android host
    When I return a valid result
    Then the bound result can be submitted, while cancel or invalid return queues nothing

  @desktop
  Scenario: Import browser feedback on desktop
    Given the generated page is open in a FLAC-capable browser
    When I play the clip, mark characters, rate it and export notes
    Then I can paste the exported JSON into the listening app

  @wrong
  Scenario: Reject feedback for another clip
    Given two clips have matching text but different audio
    When I try to bind their swapped results to the assigned clips
    Then validation rejects the mismatched audio identity

  @retry
  Scenario: Submit or retry the durable result
    Given a valid result is queued and the first upload fails
    When I retry the submission
    Then the source receives the same idempotency key and body
