@tokens
Feature: Token shapes and short forms

  A token is a prefix, a colon, and a value. The prefix names the kind of
  token; an identity's prefix is its suite, four hexadecimal digits. A
  client shows the short form of a token where the whole token does not
  fit. A client sets a word in monospace when the word has the shape of a
  token, whole or short.

  Rule: The short form of a token begins the token and keeps the shape of a token

    The short form keeps the prefix and enough of the value that a reader
    can still tell the word is a token.

    Scenario Outline: The short form of a token with the prefix "<prefix>" keeps the shape of a token
      Given a token with the prefix "<prefix>" and a value of 32 bytes
      When the caller shortens the token
      Then the short form is shorter than the token and begins it
      And the short form has the shape of a token

      Examples:
        | prefix |
        | 0001 |
        | ch |
        | msg |
        | blob |
        | peer |
        | contact |
        | invite |
        | delegation |
        | rotation |
        | quorum |
        | quorum-proposal |
        | owner |
