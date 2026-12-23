@contact
Feature: Contact tokens

  A contact tells who an identity is. An owner needs it to admit the
  identity to a channel. A client writes a contact as a token. A reader
  parses that token. The token is the prefix `contact:` followed by the
  lowercase hexadecimal canonical encoding of the contact. Version 1
  holds the identity, its KEM key, and its delegation chain. Version 2
  adds the version byte 2 and the name that the identity signed.

  Rule: A contact token keeps its encoding and parses back

    The caller writes the contact of that version. The reader parses the
    token and gives the same contact. A contact without a name has a
    token of version 1.

    Scenario Outline: A contact of version <version> keeps its encoding and parses back
      Given a contact of version <version>
      When the caller writes the contact
      Then the contact token is "<token>"
      And the reader parses "<token>" as that contact

      Examples:
        | version | token |
        | 1 | contact:012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc012016da84ab0a2507996c37e5994a6512fe3f8044e77278b7ac85494411870fdc1900 |
        | 2 | contact:012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc012016da84ab0a2507996c37e5994a6512fe3f8044e77278b7ac85494411870fdc190002012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc03416461040140dd82b85f971c08201ec4d196d1152c798dfad83c0a342c66868fb673563bacb8b8898ddd6e15d46e47366a646502b92a29f40e36268d53e0acb61c73365cd206 |

  Rule: The reader refuses a contact token whose version or signed name is not valid

    The signature shows that the identity of the contact chose the name.
    It does not show that the name is true.

    Scenario Outline: The reader refuses a contact token that <defect>
      When the reader parses the contact token "<token>"
      Then the reader refuses the contact

      Examples:
        | defect | token |
        | has a name that the identity did not sign | contact:012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc012016da84ab0a2507996c37e5994a6512fe3f8044e77278b7ac85494411870fdc190002012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc03457665040140dd82b85f971c08201ec4d196d1152c798dfad83c0a342c66868fb673563bacb8b8898ddd6e15d46e47366a646502b92a29f40e36268d53e0acb61c73365cd206 |
        | has a name that another identity signed | contact:0120dd348d49c0706b3f25ec4d87c3539c84966f0e1402bd381d3190d93b3fbf212a012016da84ab0a2507996c37e5994a6512fe3f8044e77278b7ac85494411870fdc190002012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc03416461040140dd82b85f971c08201ec4d196d1152c798dfad83c0a342c66868fb673563bacb8b8898ddd6e15d46e47366a646502b92a29f40e36268d53e0acb61c73365cd206 |
        | has a version byte other than 2 before the name | contact:012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc012016da84ab0a2507996c37e5994a6512fe3f8044e77278b7ac85494411870fdc190003012048c5382ee18a8d68f2fd47f3587633b6c9b6cb598cfd7e7703d0fa60089681dc03416461040140dd82b85f971c08201ec4d196d1152c798dfad83c0a342c66868fb673563bacb8b8898ddd6e15d46e47366a646502b92a29f40e36268d53e0acb61c73365cd206 |
