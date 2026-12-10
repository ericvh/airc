Feature: Resending a message after cutover
  A message outside the cutover boundary can wait for a resend.
  A resend copies the message and its attachments to the successor channel.

  @resend_attachment
  Scenario: An offline reader gets the resent file when the sender is offline
    Given Alice creates a channel
    And Ben and Cara join as writers
    And the replicas synchronize
    And Ben sends "Source report"
    And the replicas synchronize

    When Alice sets the cutover boundary
    And Ben sends "Updated report" with the file "report.txt" that contains "Report contents"
    And Alice applies the cutover on all replicas
    And the replicas synchronize
    Then Ben reads these messages: "Source report"
    And only "Updated report" is pending for Ben to resend

    When Alice starts the successor channel
    And Ben follows the successor channel
    And Cara follows the successor channel
    And the replicas synchronize
    And Cara goes offline
    And Ben resends "Updated report" twice
    And the replicas synchronize
    And Ben goes offline
    And Cara comes online
    And the replicas synchronize
    Then Cara reads one copy of the resent "Updated report" in the successor
    And Cara opens "report.txt" from the resent "Updated report" and reads "Report contents"
