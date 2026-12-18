Feature: Android system speech

  @prepare
  Scenario: Prepare the voice
    Given the shared folder is accessible
    When I load a voice successfully
    Then the app publishes that voice only on commit

  @settings
  Scenario: Select ggtts in Settings
    Given the service is registered
    When I select ggtts as the preferred engine
    Then Settings shows ggtts

  @language
  Scenario: Choose Cantonese
    Given a Cantonese voice is saved
    When I choose Chinese Hong Kong
    Then the same Cantonese model is available under Chinese

  @sample
  Scenario: Listen to an example
    Given the engine is selected
    When I request an example
    Then the engine supplies a sentence in the selected language

  @explicit
  Scenario: Request the engine by package
    Given another engine is preferred
    When a client explicitly selects the ggtts package
    Then the client targets ggtts directly

  @book
  Scenario: Assign Chinese in ReadEra
    Given multilingual mode is on
    When I assign ggtts under Chinese for this book
    Then Chinese text is routed to the Hong Kong voice

  @read
  Scenario: Stream to Android
    Given a supported voice is ready
    When a client requests speech
    Then the callback receives start then audio then done

  @stop
  Scenario: Stop the request
    Given speech is streaming
    When the client stops
    Then no successful completion is sent

  @missing
  Scenario: Restore folder access
    Given a saved model cannot be reopened
    When a client asks to read
    Then the engine reports ERROR_NOT_INSTALLED_YET and releases the gate

  @busy
  Scenario: Wait for the app
    Given the app is reading
    When a system request arrives
    Then the engine refuses it with ERROR_SERVICE

  @unsupported
  Scenario: Change unsupported locale
    Given a client wants Mandarin
    When it looks for zh-CN or zh-TW
    Then no Cantonese voice is listed for those locales

  @retry
  Scenario: Release the failed engine
    Given a model is cached
    When synthesis fails
    Then the cache releases the model and clears its busy flag
