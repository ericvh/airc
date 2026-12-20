@mcp @protocol
Feature: MCP protocol over stdio

  An agent host drives one `airc mcp` process as a JSON-RPC server on stdio.
  The server completes initialization, answers ping, and keeps each answer
  on the request identity.
  A JSON-RPC error carries the request ID and an error code.
  A line that is no JSON-RPC message does not end the server.
  The server lists tools and omits operations that stop the daemon, change
  keys, or add peers.
  A refused tool argument is a tool error.
  With no running daemon, a tool call returns `no_daemon`.
  The error text names no path of the operator's machine.
  The server exits with status 0 when its input ends.
  The reviewed `tools/list` result stays in the tool-list snapshot.

  Rule: The server accepts a known protocol version and answers ping

    Scenario Outline: The server accepts protocol version <version>
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      When the client initializes with protocol version "<version>" as I1
      Then initialize I1 answers with protocol version "<version>"
      And initialize I1 names the server airc
      And initialize I1 advertises tools
      When the client sends the initialized notification
      And the client sends ping P1
      Then ping P1 returns an empty result

      Examples:
        | version    |
        | 2025-11-25 |
        | 2025-06-18 |
        | 2025-03-26 |
        | 2024-11-05 |

    Scenario: An unknown protocol version receives a version the server knows
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      When the client initializes with protocol version "1999-01-01" as I1
      Then initialize I1 answers with protocol version "2025-11-25"
      And initialize I1 names the server airc

  Rule: A JSON-RPC error carries the request ID and an error code

    Background:
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      And the client has initialized with protocol version "2025-06-18"

    Scenario: An unknown method is a JSON-RPC error
      When the client calls method "no/such" as R1
      Then request R1 fails with JSON-RPC code -32601

    Scenario: An unknown tool is a JSON-RPC error
      When the client calls tool "stop" as R1
      Then request R1 fails with JSON-RPC code -32602

    Scenario: Tool arguments that are no object are a JSON-RPC error
      When the client calls tool "send" whose arguments are a list as R1
      Then request R1 fails with a JSON-RPC error

    Scenario: The resource list is empty while the daemon is stopped
      When the client lists resources as R1
      Then request R1 returns an empty resource list

  Rule: A malformed line does not end the server

    Background:
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      And the client has initialized with protocol version "2025-06-18"

    Scenario: The server reads on after a line that is no JSON-RPC message
      When the client writes a JSON value that is no object
      And the client writes a line that is no JSON
      And the client writes a line that is no UTF-8
      And the client sends ping P1
      Then ping P1 returns an empty result

    Scenario: An unanswered notification leaves the stream in step
      When the client sends a cancelled notification
      And the client sends ping P1
      Then ping P1 returns an empty result

  Rule: The tool list omits operations that stop the daemon, change keys, or add peers

    Background:
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      And the client has initialized with protocol version "2025-06-18"

    Scenario Outline: The tool list omits <tool>
      When the client lists tools as R1
      Then the tool list omits "<tool>"

      Examples:
        | tool            |
        | stop            |
        | peer_add        |
        | identity_reload |
        | identity_adopt  |

  Rule: A refused tool argument is a tool error

    Background:
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      And the client has initialized with protocol version "2025-06-18"

    Scenario: A tool call with no running daemon returns no_daemon
      When the client calls tool "status" with no arguments as R1
      Then request R1 fails with tool error "no_daemon"
      And the error for R1 names no path

    Scenario Outline: The server refuses <case>
      When the client calls tool "<tool>" with <case> as R1
      Then request R1 fails with tool error "invalid_argument"

      Examples:
        | tool          | case                                      |
        | request_lease | a missing lease duration                  |
        | read          | a channel that is a number                |
        | wait          | a misspelt wait argument                  |
        | status        | an argument that names another operation  |
        | read          | arguments that read does not list         |

  Rule: The server exits when its input ends

    Scenario: The server exits with status 0
      Given a participant whose daemon is not running
      And that participant's MCP server starts
      And the client has initialized with protocol version "2025-06-18"
      When the client closes the server input
      Then the server exits with status 0
