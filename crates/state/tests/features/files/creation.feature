@state_file_creation
Feature: Publishing a new state file

  Rule: Creating a new state file publishes its complete contents at a vacant path

    Scenario: A new file contains the complete binary record
      When the operator creates a state file with a binary record
      Then the state file contains the complete record

  Rule: Publishing a new state file preserves a prior entry at its path

    Scenario: A regular file already occupies the path
      Given the operator created a state file with a binary record
      When the operator tries to create the file with different contents
      Then creation is refused because the path is in use
      And the state file contains the complete record

    @unix
    Scenario: A dangling symbolic link already occupies the path
      Given the state file path is a symbolic link to an absent file
      When the operator tries to create the file with different contents
      Then creation is refused because the path is in use
      And the link remains and its target is still absent
