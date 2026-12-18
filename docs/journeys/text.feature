Feature: Paste or share text

  @paste
  Scenario: Paste into Reader
    Given a book is open
    When I paste a passage
    Then Reader shows the pasted passage with an Undo action

  @undo
  Scenario: Undo a pasted replacement
    Given a paste has just replaced my open book
    When I choose Undo
    Then Reader restores the book and selected chapter

  @preview
  Scenario: Review cold and warm shares
    Given Reader has a draft
    When a share arrives at launch or while the app is open
    Then Reader previews the share and preserves the draft until I choose

  @busy
  Scenario: Wait without overwriting
    Given Reader preparation is still busy
    When an Android share arrives
    Then the queued share cannot replace my current text or start a read

  @discard
  Scenario: Discard a share
    Given a shared passage is waiting for review
    When I choose Discard
    Then Reader keeps my current text or book

  @use
  Scenario: Use the passage in Reader
    Given a shared passage is waiting for review
    When I choose Use
    Then Reader shows the new text and awaits a separate Speak action
