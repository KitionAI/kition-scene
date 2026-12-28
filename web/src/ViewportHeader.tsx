import { Button, Checkbox, Choice, IconButton, MenuButton, Popover, PopoverContent, PopoverTrigger, useKitEditor, type IconComponent } from '@kition/base/editor'
import { BlendIcon, CircleDashedIcon, CircleIcon, GlobeIcon, LayersIcon, SelectEdgeIcon, SelectFaceIcon, SelectVertexIcon, SunIcon } from '@kition/tessera/icons/react'
import { MenuRows } from './PointerMenu'
import { buildRows, headerMenus, MODE_LABELS, modesFor, type MenuContext, type SceneMode } from './menus'
import { OrientationControl, PivotControl, SnapControl } from './TransformControls'
import { TRANSFORM_MODES } from './gesture'
import { focusEditor } from './NumberBox'
import type { SceneInfo } from './scene'
import { NO_PICTURE, gpuShown } from './selection'

/** Edit mode's select-mode icons. */
const SELECT_ICONS = { vertex: SelectVertexIcon, edge: SelectEdgeIcon, face: SelectFaceIcon }

const SHADING: Array<{ mode: SceneInfo['shading']; key: string; icon: IconComponent }> = [
  { mode: 'wireframe', key: 'wireframe', icon: CircleDashedIcon },
  { mode: 'solid', key: 'solid', icon: CircleIcon },
  { mode: 'material', key: 'materialPreview', icon: GlobeIcon },
  { mode: 'rendered', key: 'rendered', icon: SunIcon },
]

/**
 * The 3D viewport's header along its top edge (it stops before the navigation gizmo): the mode
 * drop-down, edit mode's vertex / edge / face buttons and the mode's menus on the left; the
 * transform orientation, pivot point and snapping, the overlays' popover and the four shading
 * buttons on the right. The bar itself lets the pointer through to the picture; its controls do not.
 */
export function ViewportHeader({ info, context, onMode, readOnly }: { info: SceneInfo; context: MenuContext; onMode: (mode: SceneMode) => void; readOnly: boolean }) {
  const editor = useKitEditor()
  const { t, phrase } = editor
  const run = (id: string, params: Record<string, unknown>) => {
    void editor.run(id, params)
    focusEditor()
  }
  const modes = modesFor(info)
  const menus = readOnly ? headerMenus(info.mode).filter((menu) => menu.name === 'View') : headerMenus(info.mode)
  return (
    <div className="scene-header" data-testid="scene-header" data-mode={info.mode} onPointerDown={(event) => event.target !== event.currentTarget && event.stopPropagation()}>
      <div className="scene-header-start">
        {/* A read-only document enters no editing mode: no mode drop-down. */}
        {readOnly ? null : (
          <Choice
            label={t('modeChoice')}
            quiet
            value={info.mode}
            disabled={modes.length < 2}
            choices={(modes.includes(info.mode) ? modes : [info.mode, ...modes]).map((mode) => [mode, t(MODE_LABELS[mode])] as const)}
            onChange={(mode: SceneMode) => {
              onMode(mode)
              focusEditor()
            }}
            testId="scene-mode-select"
          />
        )}
        {info.mode === 'edit' && !readOnly ? (
          <span className="scene-header-group" role="group" aria-label={t('selectMode')}>
            {(['vertex', 'edge', 'face'] as const).map((kind, index) => (
              <IconButton
                key={kind}
                icon={SELECT_ICONS[kind]}
                label={`${t(`${kind}Mode`)} (${index + 1})`}
                pressed={info.select === kind}
                onClick={() => run('mesh.selectMode', { mode: kind })}
                data-testid={`scene-select-${kind}`}
              />
            ))}
          </span>
        ) : null}
        <span className="scene-header-menus" role="menubar" aria-label={t('headerMenus')}>
          {menus.map((menu) => (
            <MenuButton
              key={menu.name}
              trigger={({ open, toggle }) => (
                <Button variant="ghost" className="scene-header-menu" aria-expanded={open} aria-haspopup="menu" onClick={toggle} data-testid={`scene-header-menu-${menu.name}`}>
                  {phrase(menu.label)}
                </Button>
              )}
            >
              <MenuRows rows={buildRows(menu.items, context)} prefix="scene-header" />
            </MenuButton>
          ))}
        </span>
      </div>
      <div className="scene-header-end">
        {!readOnly && TRANSFORM_MODES.includes(info.mode) ? (
          <>
            <OrientationControl info={info} />
            <PivotControl info={info} />
            <SnapControl info={info} />
          </>
        ) : null}
        <IconButton
          icon={BlendIcon}
          label={t('xray')}
          pressed={info.xray}
          onClick={() => {
            void editor.session.run('view.toggleXray', {}, gpuShown.on ? NO_PICTURE : null)
            focusEditor()
          }}
          data-testid="scene-xray"
        />
        <Popover>
          <PopoverTrigger asChild>
            <IconButton icon={LayersIcon} label={t('overlays')} data-testid="scene-overlays" />
          </PopoverTrigger>
          <PopoverContent align="end" className="scene-overlays-popover">
            <div className="scene-overlays" data-testid="scene-overlays-panel">
              <Checkbox label={t('grid')} checked={info.grid} onChange={(on) => run('view.grid', { on })} testId="scene-grid" />
            </div>
          </PopoverContent>
        </Popover>
        <span className="scene-header-group" role="group" aria-label={t('shadingMode')}>
          {SHADING.map((item) => (
            <IconButton key={item.mode} icon={item.icon} label={t(item.key)} pressed={info.shading === item.mode} onClick={() => run('view.shading', { mode: item.mode })} data-testid={`scene-shading-${item.mode}`} />
          ))}
        </span>
      </div>
    </div>
  )
}
