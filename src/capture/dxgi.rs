//! AmbiHDR — нативный захват экрана через DXGI Desktop Duplication + GPU downscale (1-pass PS / mipmap fallback).

use crate::capture::{CaptureBackend, CaptureError, CaptureFormat, FrameInfo};
use std::time::Instant;
use windows::core::{Interface, PCSTR, HRESULT};
use windows::Win32::Foundation::{E_ACCESSDENIED, HMODULE};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RenderTargetView, ID3D11Resource, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
    D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO,
};

const ACQUIRE_TIMEOUT_MS: u32 = 32;
const MIP_LEVEL: u32 = 4;

const DXGI_ERR_INVALID_CALL: HRESULT = HRESULT(0x887A0001u32 as i32);
const DXGI_ERR_NOT_CURRENTLY_AVAILABLE: HRESULT = HRESULT(0x887A0022u32 as i32);
const DXGI_ERR_SESSION_DISCONNECTED: HRESULT = HRESULT(0x887A0028u32 as i32);

const DOWNSCALE_HLSL: &str = r#"
Texture2D src_tex : register(t0);
SamplerState lin_samp : register(s0);

struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VSOut vs_main(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

float4 ps_main(VSOut i) : SV_TARGET {
    // 4-tap rotated/box supersample для чистого даунскейла без алиасинга
    float2 texel = 1.0 / float2(3840.0, 2160.0);
    uint w, h;
    src_tex.GetDimensions(w, h);
    if (w > 0 && h > 0) {
        texel = 1.0 / float2((float)w, (float)h);
    }
    float2 d = texel * 1.5;
    float4 c = src_tex.Sample(lin_samp, i.uv + float2(-d.x, -d.y));
    c += src_tex.Sample(lin_samp, i.uv + float2( d.x, -d.y));
    c += src_tex.Sample(lin_samp, i.uv + float2(-d.x,  d.y));
    c += src_tex.Sample(lin_samp, i.uv + float2( d.x,  d.y));
    return c * 0.25;
}
"#;

#[inline]
fn is_transient_access_error(code: HRESULT) -> bool {
    code == DXGI_ERROR_ACCESS_LOST
        || code == E_ACCESSDENIED
        || code == DXGI_ERR_NOT_CURRENTLY_AVAILABLE
        || code == DXGI_ERR_SESSION_DISCONNECTED
        || code == DXGI_ERR_INVALID_CALL
}

struct FrameGuard<'a> {
    dupl: &'a IDXGIOutputDuplication,
}

impl Drop for FrameGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.dupl.ReleaseFrame();
        }
    }
}

struct ShaderPass {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
}

enum DownscaleMode {
    FastShader {
        _rt_tex: ID3D11Texture2D,
        rt_res: ID3D11Resource,
        rtv: ID3D11RenderTargetView,
    },
    MipFallback {
        _mip_tex: ID3D11Texture2D,
        mip_res: ID3D11Resource,
        mip_srv: ID3D11ShaderResourceView,
    },
}

struct PipelineTextures {
    mode: DownscaleMode,
    _staging: ID3D11Texture2D,
    staging_res: ID3D11Resource,
    tex_size: (u32, u32, DXGI_FORMAT),
    small_w: u32,
    small_h: u32,
}

pub struct DxgiCapture {
    device: Option<ID3D11Device>,
    context: Option<ID3D11DeviceContext>,
    duplication: Option<IDXGIOutputDuplication>,
    shader_pass: Option<ShaderPass>,
    pipeline: Option<PipelineTextures>,
    format: CaptureFormat,
    adapter_index: u32,
    output_index: u32,
}

impl DxgiCapture {
    pub fn new(adapter_index: u32) -> Result<Self, CaptureError> {
        let mut cap = Self {
            device: None,
            context: None,
            duplication: None,
            shader_pass: None,
            pipeline: None,
            format: CaptureFormat::SdrU8,
            adapter_index,
            output_index: 0,
        };
        cap.init_all()?;
        Ok(cap)
    }

    fn compile_shader_pass(device: &ID3D11Device) -> Option<ShaderPass> {
        unsafe {
            let src = DOWNSCALE_HLSL.as_bytes();
            let mut vs_blob: Option<ID3DBlob> = None;
            let mut ps_blob: Option<ID3DBlob> = None;

            D3DCompile(
                src.as_ptr() as *const _,
                src.len(),
                PCSTR::null(),
                None,
                None,
                PCSTR(b"vs_main\0".as_ptr()),
                PCSTR(b"vs_5_0\0".as_ptr()),
                0,
                0,
                &mut vs_blob,
                None,
            )
            .ok()?;

            D3DCompile(
                src.as_ptr() as *const _,
                src.len(),
                PCSTR::null(),
                None,
                None,
                PCSTR(b"ps_main\0".as_ptr()),
                PCSTR(b"ps_5_0\0".as_ptr()),
                0,
                0,
                &mut ps_blob,
                None,
            )
            .ok()?;

            let vs_blob = vs_blob?;
            let ps_blob = ps_blob?;

            let vs_slice = std::slice::from_raw_parts(
                vs_blob.GetBufferPointer() as *const u8,
                vs_blob.GetBufferSize(),
            );
            let ps_slice = std::slice::from_raw_parts(
                ps_blob.GetBufferPointer() as *const u8,
                ps_blob.GetBufferSize(),
            );

            let mut vs: Option<ID3D11VertexShader> = None;
            device.CreateVertexShader(vs_slice, None, Some(&mut vs)).ok()?;
            let mut ps: Option<ID3D11PixelShader> = None;
            device.CreatePixelShader(ps_slice, None, Some(&mut ps)).ok()?;

            let samp_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler: Option<ID3D11SamplerState> = None;
            device
                .CreateSamplerState(&samp_desc, Some(&mut sampler))
                .ok()?;

            Some(ShaderPass {
                vs: vs?,
                ps: ps?,
                sampler: sampler?,
            })
        }
    }

    fn init_all(&mut self) -> Result<(), CaptureError> {
        self.duplication = None;
        self.pipeline = None;
        self.shader_pass = None;
        self.device = None;
        self.context = None;

        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()
                .map_err(|e| CaptureError::Other(format!("CreateDXGIFactory1: {e}")))?;

            let adapter: IDXGIAdapter1 = factory
                .EnumAdapters1(self.adapter_index)
                .map_err(|_| CaptureError::NoDevice)?;

            let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;

            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                Default::default(),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .or_else(|_| {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    Default::default(),
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            })
            .map_err(|e| CaptureError::Other(format!("D3D11CreateDevice: {e}")))?;

            let device = device.ok_or(CaptureError::NoDevice)?;
            let context = context.ok_or(CaptureError::NoDevice)?;

            let output = adapter
                .EnumOutputs(self.output_index)
                .map_err(|_| CaptureError::NoDevice)?;

            let supported_formats = [
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                DXGI_FORMAT_B8G8R8A8_UNORM,
            ];

            let duplication = if let Ok(output5) = output.cast::<IDXGIOutput5>() {
                output5.DuplicateOutput1(&device, 0, &supported_formats)
            } else {
                let output1: IDXGIOutput1 = output
                    .cast()
                    .map_err(|e| CaptureError::Other(format!("Cast IDXGIOutput1: {e}")))?;
                output1.DuplicateOutput(&device)
            }
            .map_err(|e| {
                if is_transient_access_error(e.code()) {
                    CaptureError::AccessLost
                } else {
                    CaptureError::Other(format!("DuplicateOutput: {e}"))
                }
            })?;

            self.shader_pass = Self::compile_shader_pass(&device);
            self.device = Some(device);
            self.context = Some(context);
            self.duplication = Some(duplication);
        }

        Ok(())
    }

    fn ensure_pipeline_textures(
        &mut self,
        width: u32,
        height: u32,
        fmt: DXGI_FORMAT,
    ) -> Result<&PipelineTextures, CaptureError> {
        let needs_rebuild = match &self.pipeline {
            Some(p) => p.tex_size != (width, height, fmt),
            None => true,
        };

        if needs_rebuild {
            let device = self.device.as_ref().ok_or(CaptureError::NoDevice)?;
            let sw = (width >> MIP_LEVEL).max(1);
            let sh = (height >> MIP_LEVEL).max(1);

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: sw,
                Height: sh,
                MipLevels: 1,
                ArraySize: 1,
                Format: fmt,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };

            unsafe {
                let mode = if self.shader_pass.is_some() {
                    let rt_desc = D3D11_TEXTURE2D_DESC {
                        Width: sw,
                        Height: sh,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: fmt,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                        CPUAccessFlags: 0,
                        MiscFlags: 0,
                    };
                    let mut rt_tex: Option<ID3D11Texture2D> = None;
                    device
                        .CreateTexture2D(&rt_desc, None, Some(&mut rt_tex))
                        .map_err(|e| CaptureError::Other(format!("CreateTexture2D rt: {e}")))?;
                    let rt_tex = rt_tex.ok_or(CaptureError::NoDevice)?;
                    let rt_res: ID3D11Resource = rt_tex
                        .cast()
                        .map_err(|e| CaptureError::Other(format!("Cast rt resource: {e}")))?;
                    let mut rtv: Option<ID3D11RenderTargetView> = None;
                    device
                        .CreateRenderTargetView(&rt_res, None, Some(&mut rtv))
                        .map_err(|e| CaptureError::Other(format!("CreateRTV: {e}")))?;
                    DownscaleMode::FastShader {
                        _rt_tex: rt_tex,
                        rt_res,
                        rtv: rtv.ok_or(CaptureError::NoDevice)?,
                    }
                } else {
                    let mip_desc = D3D11_TEXTURE2D_DESC {
                        Width: width,
                        Height: height,
                        MipLevels: MIP_LEVEL + 1,
                        ArraySize: 1,
                        Format: fmt,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0)
                            as u32,
                        CPUAccessFlags: 0,
                        MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                    };
                    let mut mip_tex: Option<ID3D11Texture2D> = None;
                    device
                        .CreateTexture2D(&mip_desc, None, Some(&mut mip_tex))
                        .map_err(|e| CaptureError::Other(format!("CreateTexture2D mip: {e}")))?;
                    let mip_tex = mip_tex.ok_or(CaptureError::NoDevice)?;
                    let mip_res: ID3D11Resource = mip_tex
                        .cast()
                        .map_err(|e| CaptureError::Other(format!("Cast mip resource: {e}")))?;
                    let mut srv: Option<ID3D11ShaderResourceView> = None;
                    device
                        .CreateShaderResourceView(&mip_res, None, Some(&mut srv))
                        .map_err(|e| CaptureError::Other(format!("CreateSRV: {e}")))?;
                    DownscaleMode::MipFallback {
                        _mip_tex: mip_tex,
                        mip_res,
                        mip_srv: srv.ok_or(CaptureError::NoDevice)?,
                    }
                };

                let mut staging: Option<ID3D11Texture2D> = None;
                device
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                    .map_err(|e| CaptureError::Other(format!("CreateTexture2D staging: {e}")))?;
                let staging = staging.ok_or(CaptureError::NoDevice)?;

                let staging_res: ID3D11Resource = staging
                    .cast()
                    .map_err(|e| CaptureError::Other(format!("Cast staging resource: {e}")))?;

                self.pipeline = Some(PipelineTextures {
                    mode,
                    _staging: staging,
                    staging_res,
                    tex_size: (width, height, fmt),
                    small_w: sw,
                    small_h: sh,
                });
            }
        }

        self.pipeline.as_ref().ok_or(CaptureError::NoDevice)
    }

    pub fn grab_into(&mut self, out: &mut FrameInfo) -> Result<bool, CaptureError> {
        let dupl = self
            .duplication
            .as_ref()
            .ok_or(CaptureError::NoDevice)?
            .clone();

        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut desktop_resource: Option<IDXGIResource> = None;

        unsafe {
            if let Err(err) =
                dupl.AcquireNextFrame(ACQUIRE_TIMEOUT_MS, &mut frame_info, &mut desktop_resource)
            {
                if err.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(false);
                }
                if is_transient_access_error(err.code()) {
                    self.duplication = None;
                    return Err(CaptureError::AccessLost);
                }
                return Err(CaptureError::Other(format!("AcquireNextFrame: {err}")));
            }
        }

        let _guard = FrameGuard { dupl: &dupl };

        // Игнорируем обновления только курсора без перерисовки кадра
        if frame_info.LastPresentTime == 0 {
            return Ok(false);
        }

        let resource = desktop_resource.ok_or(CaptureError::NoDevice)?;
        let src_tex: ID3D11Texture2D = resource
            .cast()
            .map_err(|e| CaptureError::Other(format!("Cast ID3D11Texture2D: {e}")))?;

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            src_tex.GetDesc(&mut desc);
        }

        let (cap_fmt, bpp) = if desc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT {
            (CaptureFormat::HdrFloat, 8usize)
        } else if desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
            || desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        {
            (CaptureFormat::SdrU8, 4usize)
        } else {
            return Err(CaptureError::FormatNotSupported(format!(
                "DXGI_FORMAT({})",
                desc.Format.0
            )));
        };
        self.format = cap_fmt;

        self.ensure_pipeline_textures(desc.Width, desc.Height, desc.Format)?;

        let device = self.device.as_ref().ok_or(CaptureError::NoDevice)?;
        let context = self.context.as_ref().ok_or(CaptureError::NoDevice)?;
        let pipe = self.pipeline.as_ref().ok_or(CaptureError::NoDevice)?;

        let src_res: ID3D11Resource = src_tex
            .cast()
            .map_err(|e| CaptureError::Other(format!("Cast src resource: {e}")))?;

        unsafe {
            match (&pipe.mode, &self.shader_pass) {
                (DownscaleMode::FastShader { rt_res, rtv, .. }, Some(pass)) => {
                    let mut src_srv: Option<ID3D11ShaderResourceView> = None;
                    device
                        .CreateShaderResourceView(&src_res, None, Some(&mut src_srv))
                        .map_err(|e| CaptureError::Other(format!("Create src SRV: {e}")))?;
                    let src_srv = src_srv.ok_or(CaptureError::NoDevice)?;

                    let vp = D3D11_VIEWPORT {
                        TopLeftX: 0.0,
                        TopLeftY: 0.0,
                        Width: pipe.small_w as f32,
                        Height: pipe.small_h as f32,
                        MinDepth: 0.0,
                        MaxDepth: 1.0,
                    };
                    context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    context.RSSetViewports(Some(&[vp]));
                    context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                    context.VSSetShader(&pass.vs, None);
                    context.PSSetShader(&pass.ps, None);
                    context.PSSetSamplers(0, Some(&[Some(pass.sampler.clone())]));
                    context.PSSetShaderResources(0, Some(&[Some(src_srv)]));
                    context.Draw(3, 0);

                    // Отвязываем SRV, чтобы не удерживать ссылку на DXGI-текстуру до ReleaseFrame
                    context.PSSetShaderResources(0, Some(&[None]));
                    context.CopyResource(&pipe.staging_res, rt_res);
                }
                (DownscaleMode::MipFallback { mip_res, mip_srv, .. }, _) => {
                    context.CopySubresourceRegion(mip_res, 0, 0, 0, 0, &src_res, 0, None);
                    context.GenerateMips(mip_srv);
                    context.CopySubresourceRegion(
                        &pipe.staging_res,
                        0,
                        0,
                        0,
                        0,
                        mip_res,
                        MIP_LEVEL,
                        None,
                    );
                }
                _ => unreachable!(),
            }

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            if let Err(e) = context.Map(
                &pipe.staging_res,
                0,
                D3D11_MAP_READ,
                0,
                Some(&mut mapped),
            ) {
                if is_transient_access_error(e.code()) {
                    self.duplication = None;
                    return Err(CaptureError::AccessLost);
                }
                return Err(CaptureError::Other(format!("Map staging: {e}")));
            }

            let src_stride = mapped.RowPitch as usize;
            let dst_w = pipe.small_w as usize;
            let dst_h = pipe.small_h as usize;
            let dst_stride = dst_w * bpp;
            let needed = dst_stride * dst_h;

            if out.data.len() != needed {
                out.data.resize(needed, 0);
            }

            let src_ptr = mapped.pData as *const u8;
            let dst_ptr = out.data.as_mut_ptr();

            if src_stride == dst_stride {
                std::ptr::copy_nonoverlapping(src_ptr, dst_ptr, needed);
            } else {
                for y in 0..dst_h {
                    std::ptr::copy_nonoverlapping(
                        src_ptr.add(y * src_stride),
                        dst_ptr.add(y * dst_stride),
                        dst_stride,
                    );
                }
            }

            context.Unmap(&pipe.staging_res, 0);

            out.width = dst_w as u32;
            out.height = dst_h as u32;
            out.stride = dst_stride as u32;
            out.timestamp = Instant::now();
        }

        Ok(true)
    }
}

impl CaptureBackend for DxgiCapture {
    fn grab(&mut self) -> Result<Option<FrameInfo>, CaptureError> {
        let mut frame = FrameInfo {
            data: Vec::new(),
            width: 0,
            height: 0,
            stride: 0,
            timestamp: Instant::now(),
        };
        if self.grab_into(&mut frame)? {
            Ok(Some(frame))
        } else {
            Ok(None)
        }
    }

    fn restart(&mut self) {
        if let Err(e) = self.init_all() {
            eprintln!("DXGI restart error: {e}");
        }
    }

    fn format(&self) -> CaptureFormat {
        self.format
    }

    fn is_active(&self) -> bool {
        self.duplication.is_some() && self.device.is_some()
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "f16c")]
#[inline]
unsafe fn f16_to_f32_hw(bits: u16) -> f32 {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::{_mm_cvtph_ps, _mm_cvtss_f32, _mm_set1_epi16};
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::{_mm_cvtph_ps, _mm_cvtss_f32, _mm_set1_epi16};

    let v = _mm_set1_epi16(bits as i16);
    let f = _mm_cvtph_ps(v);
    _mm_cvtss_f32(f)
}

#[inline(always)]
pub fn read_hdr_channel(data: &[u8], offset: usize) -> f32 {
    let bits = u16::from_ne_bytes([data[offset], data[offset + 1]]);
    let v = {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            if std::arch::is_x86_feature_detected!("f16c") {
                unsafe { f16_to_f32_hw(bits) }
            } else {
                half::f16::from_bits(bits).to_f32()
            }
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            half::f16::from_bits(bits).to_f32()
        }
    };
    if v.is_finite() && v > 0.0 {
        v.min(100.0)
    } else {
        0.0
    }
}