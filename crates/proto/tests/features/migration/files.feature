@migration @migration_files
Feature: Migration file formats

  Owners and replicas exchange migration evidence as files. The first byte
  of a file is its format version. The rest is the canonical encoding of the
  evidence. Each format has its own version.

  Rule: A file keeps its contents and has one form

    Scenario Outline: Read a file of type <file>
      Given a file of type "<file>"
      Then the file has format version <version>
      When a replica reads the file
      Then the replica has the original contents
      When a replica reads the file with a byte added
      Then the migration check refuses: "non-canonical encoding"

      Examples:
        | file                     | version |
        | migration policy         | 1       |
        | migration proposal       | 1       |
        | migration vote           | 1       |
        | migration certificate    | 1       |
        | migration bootstrap      | 1       |
        | migration history        | 1       |
        | migration roster         | 1       |
        | history archive          | 1       |
        | history archive part     | 1       |
        | history archive manifest | 2       |
        | owner statement file     | 1       |
        | owner endorsement        | 1       |

  Rule: A replica reads only the version that it knows

    Scenario Outline: Refuse another version of type <file>
      Given a file of type "<file>"
      When a replica reads the file as the next version
      Then the migration check refuses: "unsupported <file> version"
      When a replica reads the file as version 0
      Then the migration check refuses: "unsupported <file> version"
      When a replica reads an empty file
      Then the migration check refuses: "unsupported <file> version"

      Examples:
        | file                     |
        | migration policy         |
        | migration proposal       |
        | migration vote           |
        | migration certificate    |
        | migration bootstrap      |
        | migration history        |
        | migration roster         |
        | history archive          |
        | history archive part     |
        | history archive manifest |
        | owner statement file     |
        | owner endorsement        |
