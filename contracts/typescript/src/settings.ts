// Generated from contracts/protocol.json. Do not edit.
export const settings = {
  "terminal.defaultCols": {
    "type": "integer",
    "minimum": 1,
    "maximum": 1000,
    "default": 80
  },
  "terminal.defaultRows": {
    "type": "integer",
    "minimum": 1,
    "maximum": 1000,
    "default": 24
  },
  "record.default": {
    "type": "boolean",
    "default": true
  },
  "power.keepAwake": {
    "type": "boolean",
    "default": false
  },
  "power.keepAwakeOnlyWhileAgentsWork": {
    "type": "boolean",
    "default": false
  },
  "power.batteryFloorPercent": {
    "type": "integer",
    "minimum": 10,
    "maximum": 100,
    "default": 20,
    "choices": [
      10,
      20,
      30,
      50,
      100
    ]
  },
  "harness.preferredId": {
    "type": "string",
    "maxLength": 128,
    "default": ""
  },
  "harness.defaultMode.<harnessId>": {
    "type": "string",
    "maxLength": 128,
    "default": "",
    "parameter": {
      "minLength": 1,
      "maxLength": 128
    }
  }
} as const;
