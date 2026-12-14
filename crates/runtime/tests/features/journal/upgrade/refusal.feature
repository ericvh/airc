@refusal
Feature: Unreadable journals

  Rule: A reader must refuse unreadable history

    Scenario Outline: Refuse <source>
      Given a journal containing <source>
      When I open the journal
      Then opening reports a <error>

      Examples:
        | source            | error             |
        | an invalid record | malformed journal |
        | a corrupt suffix  | malformed journal |
        | a flat file       | store error       |
        | a legacy sibling  | malformed journal |
