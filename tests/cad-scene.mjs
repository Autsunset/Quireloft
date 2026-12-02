import assert from 'node:assert/strict'
import test from 'node:test'
import { CadScene } from '../lib/cad-scene.js'

test('嵌套图块的重复文字按实例计数，跳转时定位到所选实例', () => {
  const geometry = [],
    blocks = []
  function block(commands) {
    const start = geometry.length
    geometry.push(...commands)
    blocks.push([start, geometry.length])
  }
  const insert = (id, x, y) => [4, id, 1, 0, 0, 1, x, y]
  block([...insert(1, 100, 0), ...insert(1, 400, 0)])
  block([...insert(2, 10, 20), ...insert(2, 30, 40)])
  block([3, 0xffffff, 0, 5, 7, 1, 0, 0, 1, 0, 0])
  const scene = new CadScene(
    { geometry: Float64Array.from(geometry), blocks, texts: ['AB-AB'] },
    { measureText: (text) => ({ width: 8 * text.length }) }
  )
  const matches = scene.find('AB')
  assert.equal(matches.length, 8)
  assert.equal(matches.matches.size, 1)
  assert.equal(matches.at(0).offset, 0)
  assert.deepEqual(matches.at(2).label.matrix.slice(4), [135, 47])
  assert.deepEqual(matches.at(7).label.matrix.slice(4), [435, 47])
  assert.equal(matches.at(7).offset, 3)
  assert.equal(matches.at(8), undefined)
  assert.equal(scene.find('missing').length, 0)
})
