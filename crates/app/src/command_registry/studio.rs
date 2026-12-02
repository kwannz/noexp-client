//! Command declarations, studio domain: local tools of the Preview studio (CREAO-09 narration, CREAO-15
//! offline transcription,
//! CREAO-14 FFmpeg video export).
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "studio";
    direct "check_narration_engine", CheckNarrationEngine {} => |ctx| ctx.check_narration_engine()?;
    direct "render_narration", RenderNarration { text } => |ctx| ctx.render_narration(&text).await?;
    direct "check_transcription_engine", CheckTranscriptionEngine {} => |ctx| ctx.check_transcription_engine()?;
    direct "transcribe_audio", TranscribeAudio { wav } => |ctx| ctx.transcribe_audio(&wav).await?;
    direct "check_video_encoder", CheckVideoEncoder {} => |ctx| ctx.check_video_encoder().await?;
    direct "begin_video_export", BeginVideoExport { image_count, total_millis } => |ctx| ctx.begin_video_export(image_count, total_millis)?;
    direct "append_video_frame", AppendVideoFrame { export_id, millis, png } => |ctx| ctx.append_video_frame(&export_id, millis, &png)?;
    direct "finish_video_export", FinishVideoExport { export_id } => |ctx| ctx.finish_video_export(&export_id).await?;
    direct "cancel_video_export", CancelVideoExport { export_id } => |ctx| ctx.cancel_video_export(&export_id)?;
}
