//! 职责：验证共享 JSONL 编解码器完整保留工具返回的文本与文件标记。
//! 边界与依赖：执行生产 pi_exporter 编解码路径，仅使用内存输入，不访问用户数据。
//! 核心不变量：工具输出中的文件文本不能误当作用户附件而丢弃。

use kernel::RunItem;
use serde_json::json;
use store::pi_exporter::decode_tail_run_items;

#[test]
fn tool_results_keep_file_markup_in_every_text_block() {
    let framed = "<file name=\"a.txt\">\nhello\n</file>\n";
    let entries = [json!({"type": "message", "message": {
        "role": "toolResult", "toolCallId": "call-1",
        "content": [{"type": "text", "text": "Files:"}, {"type": "text", "text": framed}]
    }})];
    let output = decode_tail_run_items(&entries);
    let [(turn, RunItem::FunctionCallOutput { call_id, output })] = output.as_slice() else {
        panic!("tool result did not produce one output item");
    };
    assert_eq!(*turn, 1);
    assert_eq!(call_id, "call-1");
    assert!(output.contains(framed), "file markup was lost: {output}");
    assert!(output.starts_with("Files:"));
}
