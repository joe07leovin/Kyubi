module.exports = {
  testEnvironment: "jsdom",
  testMatch: ["<rootDir>/tests/*.test.cjs"],
  transform: { "^.+\\.tsx?$": "<rootDir>/scripts/jest-transform.cjs" },
  moduleFileExtensions: ["tsx", "ts", "js", "cjs", "json"],
  setupFilesAfterEnv: ["@testing-library/jest-dom"],
  clearMocks: true,
};
