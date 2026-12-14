@commitments
Feature: Stable commitments

  Rule: Existing roster and attachment identifiers remain readable

    Scenario Outline: Pin <suite> bytes for <input>
      When I compute the <suite> commitment for <input>
      Then the commitment bytes are <digest>

      Examples:
        | suite        | input          | digest                                                           |
        | classic      | two voters     | ed59928b3db96f7f13444e67ee115024a001888105d1ae2c7f3b299979e4f7da |
        | classic      | no voters      | b9bce066d294a0604aebe153cfd36cfd69fb8fdc1339684c2b9c7a6fd56aba66 |
        | classic      | the attachment | 76c1af085c518f2d1e66312c15da88461f21707105825c36c822c82db0bbe049 |
        | post-quantum | two voters     | f61716390b3177b604f654a19fe7d2daef2d6ce94c92ae5ba0485567597e8ca7 |
        | post-quantum | no voters      | b9bce066d294a0604aebe153cfd36cfd69fb8fdc1339684c2b9c7a6fd56aba66 |
        | post-quantum | the attachment | 76c1af085c518f2d1e66312c15da88461f21707105825c36c822c82db0bbe049 |
        | hybrid       | two voters     | 10bf29ee11aa678c52b3aa59fbf8b7a75f3e18a3dcbd4eec2eab9761860ea790 |
        | hybrid       | no voters      | b9bce066d294a0604aebe153cfd36cfd69fb8fdc1339684c2b9c7a6fd56aba66 |
        | hybrid       | the attachment | 76c1af085c518f2d1e66312c15da88461f21707105825c36c822c82db0bbe049 |
