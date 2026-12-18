Feature: Integrate ggtts in your code

  @package
  Scenario: Choose a package
    Given I know the host and language of my app
    When I select the release archive, wheel or Android AAR
    Then I can follow the binding-specific setup

  @model
  Scenario: Choose engine and model inputs
    Given I use the default Qwen model through C
    When I load with downloads disabled and an empty cache
    Then load refuses the missing files

  @c
  Scenario: Render and reuse a C handle
    Given a C client has a loaded handle
    When it renders and then releases the PCM and handle
    Then subsequent calls need a new handle

  @py
  Scenario: Render with Python
    Given I have installed the Python binding
    When I run the first-render example on a loaded engine
    Then it writes FLAC and releases the engine

  @kt
  Scenario: Render with Kotlin
    Given I have a Kotlin binding and matching JNI library
    When I render using a loaded instance
    Then I receive samples and their sample rate

  @cb
  Scenario: Stop a C stream
    Given a C stream is delivering pieces
    When the callback returns a nonzero value
    Then the render stops with GGTTS_ERR_STOPPED

  @pb
  Scenario: Stop a Python stream
    Given a Python stream is delivering pieces
    When I break the iterator or return False from the callback
    Then the stream stops and the engine is available for another render

  @kb
  Scenario: Stop a Kotlin stream
    Given a Kotlin listener is receiving pieces
    When it returns false on the first piece
    Then renderStream returns false and the listener sees one piece

  @ci
  Scenario: Fix invalid C options
    Given load settings are unsupported
    When I call the C load function
    Then I receive an error code and message with no handle

  @pi
  Scenario: Fix invalid Python options
    Given I request an unsupported device or setting
    When I load through Python
    Then GgttsError provides a code and message

  @ki
  Scenario: Fix invalid Kotlin options
    Given a Kotlin options document has an unsupported key
    When I send it through the binding
    Then the exception reports ERR_ARG and the offending key

  @cf
  Scenario: Free the C handle
    Given the C client released its engine handle
    When it calls render with that handle
    Then the call returns a handle error

  @pf
  Scenario: Close the Python engine
    Given I have closed the Python engine
    When I render through that object
    Then the binding raises a handle error

  @kf
  Scenario: Close the Kotlin instance
    Given I close a Kotlin engine instance
    When I call capabilities on it
    Then GgttsException reports ERR_HANDLE
