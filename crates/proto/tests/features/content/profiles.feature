@profiles
Feature: Profile cards and status

  Scenario Outline: A valid <format> avatar survives encryption
    When the author seals and reopens a <format> avatar containing <data> bytes
    Then the protocol accepts the body

    Examples:
      | format | data        |
      | PNG    | maximum PNG |
      | JPEG   | JPEG        |
      | WebP   | WebP        |

  Scenario Outline: A <format> avatar cannot carry <data> bytes
    When the author seals and reopens a <format> avatar containing <data> bytes
    Then the protocol refuses the body: "avatar bytes do not match its format"

    Examples:
      | format | data |
      | PNG    | JPEG |
      | PNG    | WebP |
      | WebP   | PNG  |
      | JPEG   | PNG  |

  Scenario: The avatar exceeds the size limit
    When the author seals and reopens a PNG avatar containing oversized PNG bytes
    Then the protocol refuses the body: the avatar is too large

  Scenario Outline: A status with <fields> survives encryption
    When the author seals and reopens a status with <fields> on the control chain
    Then the protocol accepts the body

    Examples:
      | fields               |
      | a holiday and expiry |
      | only an emoji        |
      | the most text        |
      | no fields            |

  Scenario: The status exceeds the size limit
    When the author seals and reopens a status with too much text on the control chain
    Then the protocol refuses the body: the status is too large

  Scenario Outline: Reject a status with <fields> on the <chain> chain
    When the author seals and reopens a status with <fields> on the <chain> chain
    Then the protocol refuses the body: "<reason>"

    Examples:
      | fields                | chain   | reason                                 |
      | letters for the emoji | control | status emoji must be one Unicode emoji |
      | only an expiry        | control | a cleared status has no expiry         |
      | only text             | content | body is sealed under the wrong chain   |
