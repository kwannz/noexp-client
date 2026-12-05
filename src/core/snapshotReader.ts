// 职责：协调异步快照与实时变更，按最新读取代际提交和返回服务端状态。
// 边界与依赖：调用者提供真实读取、提交和错误处理；本模块不保存产品数据或重试写操作。
// 核心不变量：跨变更的快照重新读取，旧请求跟随新请求结果，所有读取失败交给统一错误入口。
// 失败契约：当前读取失败由 failed 报告并返回 null；没有成功快照时不提供替代数据。
export function createSnapshotReader<T>(
  read: () => Promise<T>,
  commit: (value: T) => void,
  failed: (error: unknown, current: boolean) => void,
) {
  let generation = 0;
  let revision = 0;
  let committedRevision: number | undefined;
  let latest: Promise<T | null> | undefined;

  const followLatest = async (): Promise<T | null> => {
    while (latest) {
      const following = latest;
      const value = await following;
      if (following !== latest) continue;
      if (value !== null && committedRevision !== revision) return load();
      return value;
    }
    return load();
  };

  function load(): Promise<T | null> {
    const requested = ++generation;
    const run = async (): Promise<T | null> => {
      while (true) {
        const started = revision;
        let value: T;
        try {
          value = await read();
        } catch (error) {
          failed(error, requested === generation);
          if (requested !== generation) return followLatest();
          return null;
        }
        if (requested !== generation) return followLatest();
        // A new read also recovers older entries that have never reached the event stream.
        if (started !== revision) continue;
        committedRevision = revision;
        commit(value);
        return value;
      }
    };
    latest = run();
    return latest;
  }

  return { load, invalidate: () => { revision += 1; } };
}
