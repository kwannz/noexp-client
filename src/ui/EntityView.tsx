/**
 * 职责：提供角色、集成和技能共用的完整管理页面。
 * 边界与依赖：复用 EntityDrawer 的加载、错误、刷新和内容壳，不重复业务操作。
 * 核心不变量：页面不覆盖导航，也不建立模态焦点陷阱；关闭返回原工作区。
 */
import { EntityDrawer, type EntityDrawerProps } from "./EntityDrawer";

type EntityViewProps = Omit<EntityDrawerProps, "presentation" | "embedded" | "widthClass">;

export function EntityView(props: EntityViewProps) {
  return <EntityDrawer {...props} presentation="page" />;
}
