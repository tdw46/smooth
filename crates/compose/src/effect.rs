//! Minimal effect graph nodes for `CompositionEffectFactory`: the compositor only needs to be
//! told which Direct2D effect it is and what its properties are.
use windows::core::*;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;

pub enum Value {
    F32(f32),
    U32(u32),
    Array(Vec<f32>),
    Bool(bool),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
pub struct Effect {
    id: GUID,
    values: Vec<Value>,
    sources: Vec<IGraphicsEffectSource>,
}

impl Effect {
    pub fn refract(sources_in: &[IGraphicsEffectSource], axis: usize, far: bool, band: f32, bend: f32, split: f32) -> Result<IGraphicsEffect> {
        let tap = |factor: f32, channel: usize| -> Result<IGraphicsEffectSource> {
            let shift = (bend * factor).min(0.94);
            let mut m = vec![1., 0., 0., 1., 0., 0.];
            m[4 + axis] = band * shift * if far { 1. } else { -1. };
            let fx: IGraphicsEffect =
                Effect { id: CLSID_D2D12DAffineTransform, values: vec![Value::U32(1), Value::U32(1), Value::Array(m), Value::F32(0.)], sources: vec![sources_in[channel].clone()] }.into();
            fx.cast()
        };
        if split == 0. {
            return tap(1., 0)?.cast();
        }
        let mut sources = Vec::with_capacity(3);
        for (channel, factor) in [1. + split, 1., 1. - split].into_iter().enumerate() {
            let mut m = vec![0.; 20];
            m[channel * 5] = 1.;
            m[15] = 1. / 3.;
            let primary: IGraphicsEffect = Effect { id: CLSID_D2D1ColorMatrix, values: vec![Value::Array(m), Value::U32(2), Value::Bool(true)], sources: vec![tap(factor, channel)?] }.into();
            sources.push(primary.cast()?);
        }
        Ok(Effect { id: CLSID_D2D1Composite, values: vec![Value::U32(9)], sources }.into())
    }

    pub fn saturation(source: IGraphicsEffectSource, amount: f32) -> IGraphicsEffect {
        Effect { id: CLSID_D2D1Saturation, values: vec![Value::F32(amount)], sources: vec![source] }.into()
    }
    pub fn blur(source: IGraphicsEffectSource, sigma: f32) -> IGraphicsEffect {
        // Deviation, optimisation (balanced), border (hard: no transparent edge creeping in).
        Effect { id: CLSID_D2D1GaussianBlur, values: vec![Value::F32(sigma), Value::U32(1), Value::U32(1)], sources: vec![source] }.into()
    }
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}
impl IGraphicsEffectSource_Impl for Effect_Impl {}
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match self.values.get(i as usize) {
            Some(Value::F32(v)) => PropertyValue::CreateSingle(*v)?.cast(),
            Some(Value::U32(v)) => PropertyValue::CreateUInt32(*v)?.cast(),
            Some(Value::Array(v)) => PropertyValue::CreateSingleArray(v)?.cast(),
            Some(Value::Bool(v)) => PropertyValue::CreateBoolean(*v)?.cast(),
            None => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, i: u32) -> Result<IGraphicsEffectSource> {
        self.sources.get(i as usize).cloned().ok_or_else(|| E_INVALIDARG.into())
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}
