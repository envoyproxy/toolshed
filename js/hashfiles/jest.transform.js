// What ts-jest makes CommonJS of still has `import.meta`, which only a module may have.
const {TsJestTransformer} = require('ts-jest')

class Transformer extends TsJestTransformer {
  process(source, path, options) {
    return super.process(
      source.replace(/\bimport\.meta\.url\b/g, "require('url').pathToFileURL(__filename).href"),
      path,
      options)
  }
}

module.exports = {createTransformer: config => new Transformer(config)}
