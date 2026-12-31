import type { Catalog } from '@kition/base/editor'

/** What an import left out of a file (leftOut.ts). */
export const LEFT_OUT_EN: Catalog = {
  leftOutComma: ', ', leftOutSemicolon: '; ', leftOutSpace: ' ', leftOutMore: 'and {count} more', leftOutNoMaterial: 'the default material',
  leftOut_pictures: 'Pictures left out, so what they cover shows its plain colour: {items}.',
  leftOut_maps: 'Textures left out, since a material here has none for them: {items}.',
  leftOut_materials: 'An object here has one material, so all its faces show the same: {items}. To keep them, give the faces of each material an object of their own in the file.',
  leftOut_wires: 'An object here has one material, so all its edges show the same: {items}. To keep them, give the edges of each material an object of their own in the file.',
  leftOut_wiresBesideFaces: 'An object here has one material, so its edges without a face show that of its faces: {items}. To keep them, give the edges of each material an object of their own in the file.',
  leftOut_facesAndWires: 'An object here has one material, so all its faces and edges show the same: {items}. To keep them, give the faces and edges of each material an object of their own in the file.',
  leftOut_points: 'Points left out, since a mesh here is faces and edges: {items}.',
  leftOut_animation: 'Animation left out, since the file has more keys than Scene reads: {items}.',
  leftOut_groups: 'Node groups of modifiers left out, since they have nodes that Scene does not read: {items}.',
  leftOut_extensions: 'Left out, since Scene does not read it: what the file says with {items}.',
  leftOutPicture: '{name} ({why})', leftOutMap: '{map} of {materials}', leftOutMaterial: '{object} shows {shown}, not {others}', leftOutPoint: '{count} of {object}',
  leftOutMap_occlusion: 'occlusion', leftOutMap_transmission: 'transmission',
  leftOutWhy_notInFile: 'it is not in the file', leftOutWhy_damaged: 'it is damaged', leftOutWhy_tooLarge: 'it takes more than 64 MiB',
  leftOutWhy_tooManyPixels: 'it has more pixels than Scene draws, 8192 on a side', leftOutWhy_otherJpeg: 'it is a kind of JPEG that Scene does not read',
  leftOutWhy_notPngOrJpeg: 'it is not a PNG or JPEG picture', leftOutWhy_notPngJpegOrWebp: 'it is not a PNG, JPEG or WebP picture',
  leftOutWhy_webp: 'it is a WebP picture that is damaged, animated or more than 8192 pixels on a side',
}

export const LEFT_OUT_ZH: Catalog = {
  leftOutComma: '、', leftOutSemicolon: '；', leftOutSpace: '', leftOutMore: '另外 {count} 个', leftOutNoMaterial: '默认材质',
  leftOut_pictures: '有图片没有导入，用到它们的地方只显示底色：{items}。',
  leftOut_maps: '有贴图没有导入，这里的材质没有对应的贴图：{items}。',
  leftOut_materials: '这里每个物体只有一种材质，所以它的面都显示同一种：{items}。想保留其他材质，请在原文件里把用同一种材质的面分成单独的物体。',
  leftOut_wires: '这里每个物体只有一种材质，所以它的边都显示同一种：{items}。想保留其他材质，请在原文件里把用同一种材质的边分成单独的物体。',
  leftOut_wiresBesideFaces: '这里每个物体只有一种材质，所以不属于面的边显示面的材质：{items}。想保留其他材质，请在原文件里把用同一种材质的边分成单独的物体。',
  leftOut_facesAndWires: '这里每个物体只有一种材质，所以它的面和边都显示同一种：{items}。想保留其他材质，请在原文件里把用同一种材质的面和边分成单独的物体。',
  leftOut_points: '有点没有导入，这里的网格只有面和边：{items}。',
  leftOut_animation: '有动画没有导入，文件里的关键帧超过了能读取的数量：{items}。',
  leftOut_groups: '有修改器的节点组没有导入，里面有这里读不了的节点：{items}。',
  leftOut_extensions: '文件里用这些扩展写的内容没有导入，这里读不了它们：{items}。',
  leftOutPicture: '{name}（{why}）', leftOutMap: '{materials}的{map}', leftOutMaterial: '{object} 显示 {shown}，不显示 {others}', leftOutPoint: '{object} 的 {count} 个点',
  leftOutMap_occlusion: '环境光遮蔽贴图', leftOutMap_transmission: '透射贴图',
  leftOutWhy_notInFile: '不在文件里', leftOutWhy_damaged: '已损坏', leftOutWhy_tooLarge: '超过 64 MiB',
  leftOutWhy_tooManyPixels: '像素太多，每边最多 8192', leftOutWhy_otherJpeg: '这种 JPEG 读不了',
  leftOutWhy_notPngOrJpeg: '不是 PNG 或 JPEG 图片', leftOutWhy_notPngJpegOrWebp: '不是 PNG、JPEG 或 WebP 图片',
  leftOutWhy_webp: 'WebP 图片已损坏、是动图，或每边超过 8192 像素',
}
