Feature: Inspect a benchmark read

  @optimize
  Scenario: Optimize for the device
    Given the profile is unset
    When I run optimization
    Then the app keeps the configuration report

  @failure
  Scenario: Handle configuration errors
    Given configuration is running
    When setup fails
    Then the app explains the failure

  @choose
  Scenario: Open Benchmark current model
    Given the model is ready
    When I open the benchmark from the menu
    Then the reader offers a benchmark run

  @fixed
  Scenario: Compare fixed runs
    Given the fixed passage has run
    When I inspect the median
    Then warm-up and failed runs do not contribute

  @live
  Scenario: Run the live profile
    Given the live profile is selected
    When I run it
    Then the scored passages follow the pinned order

  @open
  Scenario: Check report identity
    Given a live report exists
    When I reopen it
    Then the passage source digest must match

  @select
  Scenario: Select passage and attempt
    Given several rows exist
    When I choose a row
    Then the app opens the selected read ID

  @inspect
  Scenario: Inspect piece timing
    Given the trace includes source spans
    When I select a piece
    Then the matching source text is highlighted

  @mismatch
  Scenario: Reject stale timing
    Given the snapshot identifies a different read
    When I reopen the timing trace
    Then validation refuses the mismatch

  @unknown
  Scenario: Explain missing trace
    Given timing could not be captured
    When I reopen the row
    Then the unavailable reason remains visible in the data
