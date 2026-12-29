# 053 · 曲线值混入参数快照

[English](053-vst2-parameter-baseline.md) | 中文

## 症状与根因

V2P1 检查点读取当前程序和参数。宿主最后一次自动化值会遮住用户设置的底值，直接恢复旧值又可能丢掉中途的手工编辑。

## 修正

[automation.rs](../../engine/src/plugins/host/vst2/automation.rs) 在预分配槽中记录写入前后的精确读数。只有回读仍匹配才代入底值。外部修改使记录失效，切换程序或恢复时清空记录。

## 回归与边界

`vst2::automation::tests` 三项元数据检查通过。回读不精确仍可能导致撤销被拒绝，原生插件兼容性未验证。
