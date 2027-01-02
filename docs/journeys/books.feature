Feature: Open and follow an EPUB

  @open
  Scenario: Select an EPUB
    Given Reader is open on Windows or Android
    When I choose an EPUB
    Then Reader shows the book and chapter controls
    And the chapter on screen is where the book says its text starts

  @search
  Scenario: Search or choose a chapter
    Given a book is open
    When I search for a chapter and clear the query
    Then the list brings the current chapter back into view

  @scope
  Scenario: Read one chapter or continue to the end
    Given a newly opened EPUB with several chapters
    When I choose Speak or Render
    Then only the selected chapter is sent by default
    And I can turn on Read to end of book before starting a longer read

  @onward
  Scenario: Go on to the next chapter
    Given Read to end of book is on
    When the chapter that I listen to ends
    Then the next chapter plays its recording, or is read where it has none
    And each chapter keeps a recording of its own
    And Stop ends the whole reading

  @follow
  Scenario: Follow the playback position
    Given supported playback has validated timing evidence
    When the playhead advances
    Then Reader highlights the associated text span

  @browse
  Scenario: Browse and return to following
    Given the active read is following text and cannot be stopped
    When I browse elsewhere and then return to following
    Then Reader returns to the current followed position

  @invalid
  Scenario: Stop highlighting on invalid timing
    Given the desktop reader is following output handoff
    When the timing evidence becomes invalid
    Then the reader stops highlighting

  @restart
  Scenario: Read from the selected chapter
    Given a chapter is being read aloud
    When I choose another chapter
    Then the app stops and closes the current read before reading that chapter

  @audio
  Scenario: Play the audio a chapter has
    Given two chapters have audio and one of them is playing
    When I choose the other chapter
    Then its own recording plays and no new audio is made

  @cleanup
  Scenario: Keep a failed restart stopped
    Given audio cleanup fails
    When I attempt to restart at the selected chapter
    Then a new read does not begin

  @fullscreen
  Scenario: Move between chapters in full screen
    Given one chapter has audio and full screen is open
    When I go to a chapter without audio and back
    Then Speak and Render are offered only where there is no audio
    And the player of the chapter that has audio takes their place

  @rendering
  Scenario: Look at another chapter during a render
    Given a chapter is being rendered
    When I choose another chapter
    Then the render goes on for its own chapter
    And nothing starts to play

  @storybook
  Scenario: Listen to a book from start to end
    Given a storybook with a contents page, a word list and short chapters
    When I skip to the story, go on to the next chapter and open the book again later
    Then each chapter was read in its own words
    And the chapters that I heard are marked

  @linux
  Scenario: Check Linux control availability
    Given I use Linux
    When I look for EPUB reader controls
    Then control availability still needs verification
