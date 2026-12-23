@migration @owner_statements
Feature: Owner statement files

  An owner statement is a change to the key history of an owner. A statement
  file carries the change and the records that the change extends. Each
  required signer endorses the statement. The endorsements and the statement
  give the next record of the history. Olivia is the owner. Rita holds the
  recovery key.

  Background:
    Given Olivia drafts an enrollment with the recovery key of Rita

  Rule: Only the required signers endorse a statement

    Scenario: Olivia and Rita complete the enrollment
      When Olivia and Rita endorse the statement through files
      Then the statement gives a key history of the owner that it names

    Scenario: Another person cannot endorse the enrollment
      When Mallory endorses the statement
      Then the migration check refuses: "secret key does not match the declared signer"

    Scenario: The enrollment needs the recovery key
      When Olivia endorses the statement through files
      Then the migration check refuses: "insufficient owner endorsements"

  Rule: A statement file carries the history that it extends

    Background:
      Given Olivia and Rita endorse the statement through files

    Scenario: Rita recovers the owner from the statement file
      Given Rita drafts a recovery to the next key and saves it to a file
      When Rita and the next key endorse the statement through files
      Then the statement gives a key history of the owner that it names
      And the history has 2 records and the next key is active

    Scenario: The replaced key cannot endorse the recovery
      Given Rita drafts a recovery to the next key and saves it to a file
      When Olivia endorses the statement
      Then the migration check refuses: "secret key does not match the declared signer"
