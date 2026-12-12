@saved_state_upgrade
Feature: Daemon saved-state upgrades

  The daemon reads state.json to recover its tracked channels, private
  preferences, and read positions. It validates the file before startup
  replaces it. Saved-state upgrades are independent of journal replay.

  Rule: Startup upgrades each supported earlier version and keeps its original bytes

    Scenario: An unversioned file is upgraded from version 1
      Given the unversioned saved state from an earlier daemon
      When the daemon reads the saved state
      Then it returns the original values with empty defaults
      And the original file stays byte for byte unchanged
      And no upgrade backup exists
      When the daemon upgrades the saved state
      Then it returns the original values with empty defaults
      And the current state file contains the original values
      And the version 1 backup contains the original bytes
      And the state file and backup are regular files with private modes on Unix
      When the daemon upgrades the saved state again
      Then it returns the original values with empty defaults
      And the state file and backup keep their bytes

    Scenario Outline: Startup preserves saved values from version <version>
      Given state.json contains
        """
        {
          "version": <version>,
          "peers": ["peer:ab"],
          "channels": ["ch:ops"],
          "cursors": {"ch:ops": 17},
          "sub_cursors": {"ch:ops": {"msg:build": 4}},
          "mention_reads": {"ch:ops": {"msg:notice": 8}},
          "invites": [{
            "secret": "ab", "channel": "ch:ops", "writer": true,
            "full_history": false, "expires_ms": 99, "uses": 1
          }],
          "subs": {"helper": {"cursors": {"ch:ops": 3}, "sub_cursors": {}}},
          "thread_watches": {"helper": {"ch:ops": {"msg:thread": false}}},
          "later": {"helper": {"ch:ops": {"msg:saved": {"saved_ms": 20, "remind_ms": 30}}}},
          <fields added after version 2>
          "joins": ["invite:pending"]
        }
        """
      When the daemon reads the saved state
      Then it returns the original values with empty defaults
      And the original file stays byte for byte unchanged
      And no upgrade backup exists
      When the daemon upgrades the saved state
      Then it returns the original values with empty defaults
      And the current state file contains the original values
      And the version <version> backup contains the original bytes
      And the state file and backup are regular files with private modes on Unix
      When the daemon upgrades the saved state again
      Then it returns the original values with empty defaults
      And the state file and backup keep their bytes

      Examples:
        | version | fields added after version 2                                                                                                                               |
        | 1       |                                                                                                                                                            |
        | 2       |                                                                                                                                                            |
        | 3       | "activity_reads": {"id:me": ["src:1"]},                                                                                                                     |
        | 4       | "activity_reads": {"id:me": ["src:1"]}, "peer_history": {"ab": {"added_ms": 5}},                                                                             |
        | 5       | "activity_reads": {"id:me": ["src:1"]}, "peer_history": {"ab": {"added_ms": 5}}, "peer_pins": {"ab": "0003:key"},                                            |
        | 6       | "activity_reads": {"id:me": ["src:1"]}, "peer_history": {"ab": {"added_ms": 5}}, "peer_pins": {"ab": "0003:key"}, "ignores": {"id:me": [{"kind":"owner","owner":"owner:one"}]}, |
        | 7       | "activity_reads": {"id:me": ["src:1"]}, "mutes": {"id:me": [{"channel": "ch:legacy"}]}, |
        | 8       | "activity_reads_in": {"id:me": {"ch:legacy": ["msg:one"]}}, |

    Scenario: A matching backup from an interrupted upgrade can be reused
      Given the unversioned saved state from an earlier daemon
      And the version 1 backup already holds a private copy of that state
      When the daemon upgrades the saved state
      Then it returns the original values with empty defaults
      And the current state file contains the original values
      And the version 1 backup contains the original bytes
      And the state file and backup are regular files with private modes on Unix
      And the existing backup keeps its modification time

    Scenario: Startup refuses to replace a conflicting backup
      Given the unversioned saved state from an earlier daemon
      And the version 1 backup already holds different data
      When the daemon upgrades the saved state
      Then the upgrade is refused because the version 1 backup is in use
      And the state file and backup keep their bytes

  Rule: Invalid state is left untouched

    Scenario Outline: Startup refuses a malformed state file with <problem>
      Given state.json contains
        """
        <document>
        """
      When the daemon reads the saved state
      Then the daemon reports a malformed state file
      When the daemon upgrades the saved state
      Then the daemon reports a malformed state file
      And the original file stays byte for byte unchanged
      And no upgrade backup exists

      Examples:
        | problem                          | document                               |
        | a version below the minimum      | {"version": 0}                         |
        | a version written as text        | {"version": "1"}                       |
        | a null version                   | {"version": null}                      |
        | two version fields               | {"version": 1, "version": 2}           |
        | two cursor maps                  | {"version": 1, "cursors": {}, "cursors": {}} |
        | an array in place of the root    | []                                     |
        | a truncated document             | {"version":                            |

    Scenario Outline: Startup refuses a malformed body at supported version <version>
      Given state.json has version <version> and an unfamiliar cursor map
      When the daemon reads the saved state
      Then the daemon reports a malformed state file
      When the daemon upgrades the saved state
      Then the daemon reports a malformed state file
      And the original file stays byte for byte unchanged
      And no upgrade backup exists

      Examples:
        | version |
        | 1       |
        | 2       |
        | 3       |
        | 4       |
        | 5       |
        | 6       |
        | 7       |
        | 8       |
        | 9       |

    Scenario: The version is checked before the daemon interprets the body
      Given state.json has a newer version and an unfamiliar cursor map
      When the daemon reads the saved state
      Then the daemon reports the newer file version and the highest supported version
      When the daemon upgrades the saved state
      Then the daemon reports the newer file version and the highest supported version
      And the original file stays byte for byte unchanged
      And no upgrade backup exists

  Rule: A new state file is created only by the first store

    Scenario: Reading and preparing absent state leaves the directory absent
      Given the daemon has no state directory
      When the daemon reads the saved state
      Then it returns empty saved state
      And the daemon has no state directory
      When the daemon upgrades the saved state
      Then it returns empty saved state
      And the daemon has no state directory
      When the daemon stores the saved state
      Then the current state file contains empty saved state
      And no upgrade backup exists

  Rule: New writes preserve the state restored from an earlier version

    Scenario: A helper's positions are stored separately from the primary's positions
      Given the unversioned saved state from an earlier daemon
      When the daemon upgrades the saved state
      Then the current state file contains the original values
      When the daemon records these positions for helper "helper" in "ch:legacy"
        | stream      | token      | position |
        | main        |            | 3        |
        | sub-channel | msg:build  | 2        |
        | notice      | msg:notice | 3        |
      And the daemon stores the saved state
      Then the current state file contains these values
        """
        {
          "channels": ["ch:legacy"],
          "cursors": {"ch:legacy": 17},
          "sub_cursors": {"ch:legacy": {"msg:build": 4}},
          "subs": {"helper": {
            "cursors": {"ch:legacy": 3},
            "sub_cursors": {"ch:legacy": {"msg:build": 2}},
            "mention_reads": {"ch:legacy": {"msg:notice": 3}}
          }}
        }
        """

    Scenario: A peer's connection history survives a write after upgrading version 3
      Given state.json contains
        """
        {"version": 3, "peers": ["peer:ab"], "activity_reads": {"id:me": ["src:1"]}}
        """
      When the daemon upgrades the saved state
      Then the current state file contains the original values
      When the daemon records these details for peer "ab"
        | detail    | value |
        | added     | 1000  |
        | connected | 2000  |
      And the daemon stores the saved state
      Then the current state file contains these values
        """
        {
          "peers": ["peer:ab"],
          "activity_reads": {"id:me": ["src:1"]},
          "peer_history": {"ab": {"added_ms": 1000, "connected_ms": 2000}}
        }
        """

    Scenario: A peer authentication pin survives a write after upgrading version 4
      Given state.json contains
        """
        {"version": 4, "peers": ["peer:ab"], "peer_history": {"ab": {"added_ms": 5}}}
        """
      When the daemon upgrades the saved state
      Then the current state file contains the original values
      When the daemon records these details for peer "ab"
        | detail             | value   |
        | authentication pin | 0003:cd |
      And the daemon stores the saved state
      Then the current state file contains these values
        """
        {
          "peers": ["peer:ab"],
          "peer_history": {"ab": {"added_ms": 5}},
          "peer_pins": {"ab": "0003:cd"}
        }
        """
