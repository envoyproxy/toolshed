import * as core from '@actions/core'
import nock from 'nock'
import run from '../main'

beforeEach(() => {
  jest.resetModules()
  jest.spyOn(core, 'getInput').mockImplementation((name: string): string => {
    if (name === 'token') return '12345'
    if (name === 'config') return '{}'
    if (name === 'paths') return '{}'
    return ''
  })

  process.env['GITHUB_REPOSITORY'] = 'example/repository'
})

afterEach(() => {
  expect(nock.pendingMocks()).toEqual([])
  nock.isDone()
  nock.cleanAll()
})

describe('retest action', () => {
  it('runs', async () => {
    await expect(run()).resolves.not.toThrow()
  })

  it('runs only what changed paths need, and nothing when no paths changed', async () => {
    const config = JSON.stringify({js: {paths: ['js/**']}, always: {}})
    for (const [paths, js] of [
      ['["js/torun/main.ts"]', true],
      ['["py/x.py"]', false],
      ['', false],
    ] as const) {
      jest.spyOn(core, 'getInput').mockImplementation((name: string): string => {
        if (name === 'config') return config
        if (name === 'paths') return paths
        if (name === 'event') return 'pull_request'
        return ''
      })
      const setOutput = jest.spyOn(core, 'setOutput').mockImplementation(() => {})
      const setFailed = jest.spyOn(core, 'setFailed').mockImplementation(() => {})
      await run()
      expect(setFailed).not.toHaveBeenCalled()
      expect(setOutput).toHaveBeenCalledWith('runs', JSON.stringify({js, always: true}))
      setOutput.mockRestore()
      setFailed.mockRestore()
    }
  })
})
