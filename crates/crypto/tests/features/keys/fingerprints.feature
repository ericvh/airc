@fingerprints
Feature: Stable fingerprints for the same bytes
  Each input has the 32 consecutive bytes from zero through 31.

  Rule: A peer authentication fingerprint includes the suite

    Scenario Outline: Fingerprint a key tagged with the <suite> suite
      Given the <suite> suite
      When I fingerprint the peer authentication key
      Then the fingerprint is <digest>

      Examples:
        | suite        | digest                                                                                           |
        | classic      | 64e8d15948bb69320d6ee7905c95a267a047302d73106bb3db8ce02aeedfc97f6287429374122aeb4bf23a1dbc559d4b |
        | post-quantum | 9f8c6ec3e75b24334effb0ce9750538da3be71d1ac52c94b76e988c01d559d15e01e8faae2dd8ee4e67a43b9463ae7e7 |
        | hybrid       | d3c016de4870fbc79b0273421386508018659e4312798a9ccb94157d7058acf082ffdf045e3187021b59e0cf931463ef |

  Rule: A compact secret has a separate verifier for each use

    Scenario Outline: Derive a verifier for a compact <use>
      When I derive the compact <use> verifier
      Then the fingerprint is <digest>
      And debug output hides the compact secret

      Examples:
        | use        | digest                                                                                           |
        | invitation | 7cc3ddd109c94e9ca7aeb6f57c4d50ea86b067f417cc96d0f09db13e7f74f0bdda5b7f6e1333795f9535bfd138e2893e |
        | contact    | 2bc8556608539f1fd98533ae82b22bdd1228f48f59eb464a9c87b0cdbfeaaa6ef7acac4f874796d4dcba19843991ad03 |
