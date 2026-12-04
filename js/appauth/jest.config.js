const processStdoutWrite = process.stdout.write.bind(process.stdout)
process.stdout.write = (str, encoding, cb) => {
  if (typeof str !== 'string' || !str.match(/^##/)) {
    return processStdoutWrite(str, encoding, cb)
  }
  return false
}

module.exports = {
  clearMocks: true,
  moduleFileExtensions: ['js', 'mjs', 'ts'],
  setupFiles: ['<rootDir>/jest.setup.ts'],
  testEnvironment: 'node',
  testMatch: ['**/*.test.ts'],
  transform: {
    '^.+\\.m?[tj]sx?$': ['<rootDir>/jest.transform.js', {
      tsconfig: 'tsconfig.test.json',
    }],
  },
  verbose: true,
  moduleNameMapper: {
    '^@octokit/auth-app$': '<rootDir>/__mocks__/@octokit/auth-app.js',
    '^@octokit/rest$': '<rootDir>/__mocks__/@octokit/rest.js',
    '^@actions/core$': '<rootDir>/node_modules/@actions/core/lib/core.js',
    '^@actions/github$': '<rootDir>/node_modules/@actions/github/lib/github.js',
    '^@actions/exec$': '<rootDir>/node_modules/@actions/exec/lib/exec.js',
    '^@actions/io$': '<rootDir>/node_modules/@actions/io/lib/io.js',
    '^@actions/http-client$': '<rootDir>/node_modules/@actions/http-client/lib/index.js',
    '^@actions/glob$': '<rootDir>/node_modules/@actions/glob/lib/glob.js',
    '^@actions/([^/]+)/(.*)$': '<rootDir>/node_modules/@actions/$1/$2.js',
    '^@actions/([^/]+)$': '<rootDir>/node_modules/@actions/$1/lib/index.js',
  },
  transformIgnorePatterns: [],
}
